//! Backup, verification, retention and restore.
//!
//! A backup is the SQLite database (`VACUUM INTO`, so the copy is consistent
//! while the server keeps running) plus the user data directories: files,
//! workspaces, memory, skills, snapshots and plugins. Every copy is opened
//! read-only afterwards and checked with `PRAGMA integrity_check`; a copy that
//! fails the check is deleted instead of being kept as a false safety net.
//!
//! When `BACKUP_ENCRYPTION_KEY` is set the finished directory is packed into a
//! zip archive and encrypted chunk-by-chunk with AES-256-GCM, so the archive
//! is a single `.wba` file that can be shipped off the host. Without a key the
//! backup stays a plain directory (same layout as `admin backup` used before).
//!
//! The same code path serves the scheduler (nightly copies), `admin backup`
//! and `admin restore`; nothing about a backup should depend on which of them
//! triggered it.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::Utc;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

use crate::config::Config;

/// Data directories copied into every backup, in addition to the database.
const DATA_DIRS: [&str; 4] = ["files", "workspace", "memory", "skills"];
const PLUGINS_DIR: &str = "plugins";
const MAGIC: &[u8; 8] = b"WBAK0001";
const CHUNK_BYTES: usize = 1024 * 1024;
const MANIFEST: &str = "manifest.json";

#[derive(Debug, Clone)]
pub struct BackupSummary {
    pub path: PathBuf,
    pub encrypted: bool,
    pub bytes: u64,
    /// `ok`, or the first problem reported by `PRAGMA integrity_check`.
    pub integrity: String,
    pub removed: Vec<PathBuf>,
}

/// 备份目录里的一条记录。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct BackupEntry {
    pub name: String,
    pub path: String,
    pub encrypted: bool,
    pub bytes: u64,
    /// 来自备份清单；老备份可能没有。
    pub created_at: Option<String>,
    /// 来自备份清单；老备份可能没有。
    pub integrity: Option<String>,
}

/// 刚生成的备份。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct BackupCreated {
    pub path: String,
    pub encrypted: bool,
    pub bytes: u64,
    /// `ok`，或 `PRAGMA integrity_check` 报出的第一个问题。
    pub integrity: String,
    /// 因超出保留份数而被删掉的旧备份。
    pub pruned: Vec<String>,
}

impl BackupSummary {
    pub fn to_json(&self) -> BackupCreated {
        BackupCreated {
            path: self.path.to_string_lossy().to_string(),
            encrypted: self.encrypted,
            bytes: self.bytes,
            integrity: self.integrity.clone(),
            pruned: self
                .removed
                .iter()
                .map(|path| path.to_string_lossy().to_string())
                .collect(),
        }
    }
}

/// Root directory for scheduled backups: `BACKUP_DIR`, else `<data>/backups`.
pub fn root_dir(config: &Config) -> PathBuf {
    match config.backup_dir.as_deref() {
        Some(dir) if !dir.trim().is_empty() => PathBuf::from(dir),
        _ => config.data_dir.join("backups"),
    }
}

/// Snapshot storage lives outside the data directory in the compose setup.
pub fn snapshots_dir() -> PathBuf {
    PathBuf::from(std::env::var("SNAPSHOTS_DIR").unwrap_or_else(|_| "/snapshots".into()))
}

/// Restrict an identifier to `[A-Za-z0-9_-]` before using it as a path segment.
pub fn safe_scope(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .filter(|value| value.is_ascii_alphanumeric() || *value == '_' || *value == '-')
        .collect();
    if cleaned.is_empty() {
        "default".into()
    } else {
        cleaned
    }
}

pub fn copy_dir(source: &Path, target: &Path) -> std::io::Result<()> {
    if !source.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        if from.is_dir() {
            copy_dir(&from, &to)?;
        } else if from.is_file() {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Parse the configured key into a 32-byte AES key.
///
/// Accepted shapes: 32 raw bytes, base64 of 32 bytes, hex of 32 bytes. Any
/// other non-empty secret is hashed with SHA-256, so a passphrase works too and
/// never silently produces a weak key of the wrong length.
pub fn parse_key(raw: &str) -> Option<[u8; 32]> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(bytes) = STANDARD.decode(raw) {
        if bytes.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Some(key);
        }
    }
    if raw.len() == 64 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
        if let Ok(bytes) = hex_decode(raw) {
            if bytes.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                return Some(key);
            }
        }
    }
    if raw.len() == 32 {
        let mut key = [0u8; 32];
        key.copy_from_slice(raw.as_bytes());
        return Some(key);
    }
    let digest = Sha256::digest(raw.as_bytes());
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    Some(key)
}

fn hex_decode(value: &str) -> Result<Vec<u8>, ()> {
    if value.len() % 2 != 0 {
        return Err(());
    }
    let mut out = Vec::with_capacity(value.len() / 2);
    let bytes = value.as_bytes();
    for pair in bytes.chunks(2) {
        let text = std::str::from_utf8(pair).map_err(|_| ())?;
        out.push(u8::from_str_radix(text, 16).map_err(|_| ())?);
    }
    Ok(out)
}

pub fn key_for(config: &Config) -> Option<[u8; 32]> {
    config.backup_encryption_key.as_deref().and_then(parse_key)
}

/// Create one backup under `root`. Returns the summary of the new copy after
/// verification and retention pruning.
pub async fn create(
    root: &Path,
    pool: &SqlitePool,
    config: &Config,
) -> anyhow::Result<BackupSummary> {
    std::fs::create_dir_all(root)?;
    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let dir = root.join(format!("backup-{stamp}"));
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::create_dir_all(&dir)?;

    // VACUUM INTO gives a consistent snapshot while the server keeps writing.
    let target_db = dir.join("agent.db");
    let escaped = target_db.to_string_lossy().replace('\'', "''");
    sqlx::query(&format!("VACUUM INTO '{}'", escaped))
        .execute(pool)
        .await?;

    for name in DATA_DIRS {
        copy_dir(&config.data_dir.join(name), &dir.join(name))?;
    }
    let plugins = config.data_dir.join(PLUGINS_DIR);
    if plugins.exists() {
        copy_dir(&plugins, &dir.join(PLUGINS_DIR))?;
    }
    let snapshots = snapshots_dir();
    if snapshots.exists() {
        copy_dir(&snapshots, &dir.join("snapshots"))?;
    }

    let integrity = verify_dir(&dir.join("agent.db")).await;
    let manifest = json!({
        "created_at": crate::db::now_iso(),
        "version": env!("CARGO_PKG_VERSION"),
        "integrity": integrity,
        "directories": DATA_DIRS.to_vec(),
        "snapshots_included": snapshots.exists(),
        "encrypted": key_for(config).is_some(),
    });
    std::fs::write(
        dir.join(MANIFEST),
        serde_json::to_vec_pretty(&manifest).unwrap_or_default(),
    )?;

    if integrity != "ok" {
        let detail = integrity.clone();
        let _ = std::fs::remove_dir_all(&dir);
        anyhow::bail!("backup integrity check failed: {detail}");
    }

    let mut encrypted = false;
    let mut path = dir.clone();
    if let Some(key) = key_for(config) {
        let archive = root.join(format!("backup-{stamp}.zip"));
        zip_dir_parts(&dir, &archive)?;
        let sealed = root.join(format!("backup-{stamp}.wba"));
        encrypt_file(&archive, &sealed, &key)?;
        let _ = std::fs::remove_file(&archive);
        let _ = std::fs::remove_dir_all(&dir);
        path = sealed;
        encrypted = true;
    }

    let bytes = if path.is_dir() {
        dir_size(&path)
    } else {
        std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0)
    };
    let removed = prune(root, config.backup_keep, Some(&path))?;
    Ok(BackupSummary {
        path,
        encrypted,
        bytes,
        integrity,
        removed,
    })
}

/// Delete the oldest backups in `root`, keeping `keep` copies. `keep_path` is
/// never removed, so a freshly written copy survives its own retention pass.
pub fn prune(root: &Path, keep: usize, keep_path: Option<&Path>) -> anyhow::Result<Vec<PathBuf>> {
    let keep = keep.max(1);
    let mut entries: Vec<PathBuf> = match std::fs::read_dir(root) {
        Ok(read) => read
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("backup-"))
            })
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    entries.sort();
    let mut removed = Vec::new();
    let excess = entries.len().saturating_sub(keep);
    for path in entries.into_iter().take(excess) {
        if keep_path.is_some_and(|keep_path| keep_path == path.as_path()) {
            continue;
        }
        if path.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
        removed.push(path);
    }
    Ok(removed)
}

/// List existing backups, newest first.
pub fn list(root: &Path) -> Vec<BackupEntry> {
    let mut entries: Vec<(String, PathBuf)> = match std::fs::read_dir(root) {
        Ok(read) => read
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| {
                let path = entry.path();
                let name = path.file_name()?.to_str()?.to_string();
                name.starts_with("backup-").then_some((name, path))
            })
            .collect(),
        Err(_) => return Vec::new(),
    };
    entries.sort_by(|a, b| b.0.cmp(&a.0));
    entries
        .into_iter()
        .map(|(name, path)| {
            let encrypted = name.ends_with(".wba");
            let bytes = if path.is_dir() {
                dir_size(&path)
            } else {
                std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0)
            };
            let manifest: Option<Value> = std::fs::read_to_string(path.join(MANIFEST))
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok());
            BackupEntry {
                name,
                path: path.to_string_lossy().to_string(),
                encrypted,
                bytes,
                created_at: manifest
                    .as_ref()
                    .and_then(|value| value.get("created_at"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                integrity: manifest
                    .as_ref()
                    .and_then(|value| value.get("integrity"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            }
        })
        .collect()
}

pub fn dir_size(path: &Path) -> u64 {
    let Ok(read) = std::fs::read_dir(path) else {
        return 0;
    };
    read.filter_map(|entry| entry.ok())
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                dir_size(&path)
            } else {
                std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0)
            }
        })
        .sum()
}

/// `PRAGMA integrity_check` on a database file; `ok` when it passes.
pub async fn verify_dir(db_path: &Path) -> String {
    if !db_path.exists() {
        return "missing agent.db".into();
    }
    let options = SqliteConnectOptions::new()
        .filename(db_path)
        .read_only(true)
        .create_if_missing(false);
    let pool = match SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
    {
        Ok(pool) => pool,
        Err(error) => return format!("cannot open backup: {error}"),
    };
    let result: Result<String, sqlx::Error> = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&pool)
        .await;
    pool.close().await;
    match result {
        Ok(value) if value.eq_ignore_ascii_case("ok") => "ok".into(),
        Ok(value) => value,
        Err(error) => format!("integrity_check failed: {error}"),
    }
}

/// Copy a verified backup over the live data directory.
///
/// The caller must make sure no process is writing: in practice the server
/// needs to be stopped, which is why `admin restore` requires
/// `ADMIN_RESTORE_CONFIRM=1` rather than exposing this over HTTP.
pub async fn restore_into(
    source: &Path,
    config: &Config,
    key: Option<[u8; 32]>,
) -> anyhow::Result<PathBuf> {
    let materialized = materialize(source, key)?;
    let source_db = materialized.join("agent.db");
    if !source_db.exists() {
        anyhow::bail!("backup does not contain agent.db");
    }
    let integrity = verify_dir(&source_db).await;
    if integrity != "ok" {
        anyhow::bail!("backup integrity check failed: {integrity}");
    }

    let db_dir = config.data_dir.join("db");
    std::fs::create_dir_all(&db_dir)?;
    std::fs::copy(&source_db, db_dir.join("agent.db"))?;
    let _ = std::fs::remove_file(db_dir.join("agent.db-wal"));
    let _ = std::fs::remove_file(db_dir.join("agent.db-shm"));

    for name in DATA_DIRS {
        copy_dir(&materialized.join(name), &config.data_dir.join(name))?;
    }
    if materialized.join(PLUGINS_DIR).exists() {
        copy_dir(
            &materialized.join(PLUGINS_DIR),
            &config.data_dir.join(PLUGINS_DIR),
        )?;
    }
    let snapshots = snapshots_dir();
    if materialized.join("snapshots").exists() {
        copy_dir(&materialized.join("snapshots"), &snapshots)?;
    }
    Ok(materialized)
}

/// Turn any accepted backup shape into a readable directory: a directory is
/// used as-is, a `.zip` is extracted, a `.wba` archive is decrypted first.
fn materialize(source: &Path, key: Option<[u8; 32]>) -> anyhow::Result<PathBuf> {
    if source.is_dir() {
        return Ok(source.to_path_buf());
    }
    if !source.exists() {
        anyhow::bail!("backup not found: {}", source.display());
    }
    let temp_root = std::env::temp_dir().join(format!(
        "wba-restore-{}",
        Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ));
    std::fs::create_dir_all(&temp_root)?;
    let archive = if source.extension().and_then(|ext| ext.to_str()) == Some("wba") {
        let Some(key) = key else {
            anyhow::bail!("backup is encrypted; set BACKUP_ENCRYPTION_KEY to restore it");
        };
        let plain = temp_root.join("backup.zip");
        decrypt_file(source, &plain, &key)?;
        plain
    } else {
        source.to_path_buf()
    };
    let out = temp_root.join("data");
    std::fs::create_dir_all(&out)?;
    unzip_dir(&archive, &out)?;
    Ok(out)
}

fn zip_dir_parts(dir: &Path, archive: &Path) -> anyhow::Result<()> {
    let file = std::fs::File::create(archive)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut names: Vec<PathBuf> = Vec::new();
    collect_files(dir, &mut names)?;
    for path in names {
        let relative = path.strip_prefix(dir).unwrap_or(&path);
        let name = relative.to_string_lossy().replace('\\', "/");
        zip.start_file(name, options)?;
        let mut source = std::fs::File::open(&path)?;
        std::io::copy(&mut source, &mut zip)?;
    }
    zip.finish()?;
    Ok(())
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn unzip_dir(archive: &Path, out: &Path) -> anyhow::Result<()> {
    let file = std::fs::File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file)?;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        let target = out.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut sink = std::fs::File::create(&target)?;
        std::io::copy(&mut entry, &mut sink)?;
    }
    Ok(())
}

/// Encrypt `source` into `target`: `MAGIC | nonce prefix (8) | chunk*`.
/// Each chunk is `u32 len | AES-256-GCM ciphertext`, with the chunk counter
/// mixed into the nonce so truncation or reordering breaks decryption.
pub fn encrypt_file(source: &Path, target: &Path, key: &[u8; 32]) -> anyhow::Result<()> {
    let cipher =
        Aes256Gcm::new_from_slice(key).map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let mut input = std::fs::File::open(source)?;
    let mut output = std::fs::File::create(target)?;
    output.write_all(MAGIC)?;
    let prefix = uuid::Uuid::new_v4().simple().to_string();
    let prefix = prefix.as_bytes()[..8].to_vec();
    output.write_all(&prefix)?;

    let mut buffer = vec![0u8; CHUNK_BYTES];
    let mut counter: u64 = 0;
    loop {
        let read = read_full(&mut input, &mut buffer)?;
        if read == 0 {
            break;
        }
        let nonce = chunk_nonce(&prefix, counter);
        let sealed = cipher
            .encrypt(Nonce::from_slice(&nonce), &buffer[..read])
            .map_err(|_| anyhow::anyhow!("encryption failed"))?;
        output.write_all(&(read as u32).to_le_bytes())?;
        output.write_all(&sealed)?;
        counter += 1;
    }
    output.flush()?;
    Ok(())
}

pub fn decrypt_file(source: &Path, target: &Path, key: &[u8; 32]) -> anyhow::Result<()> {
    let cipher =
        Aes256Gcm::new_from_slice(key).map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let mut input = std::fs::File::open(source)?;
    let mut magic = [0u8; 8];
    input.read_exact(&mut magic)?;
    if &magic != MAGIC {
        anyhow::bail!("not a backup archive");
    }
    let mut prefix = [0u8; 8];
    input.read_exact(&mut prefix)?;
    let mut output = std::fs::File::create(target)?;
    let mut counter: u64 = 0;
    loop {
        let mut len = [0u8; 4];
        match input.read_exact(&mut len) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error.into()),
        }
        let len = u32::from_le_bytes(len) as usize;
        if len == 0 || len > CHUNK_BYTES {
            anyhow::bail!("corrupt backup archive");
        }
        let mut sealed = vec![0u8; len + 16];
        input.read_exact(&mut sealed)?;
        let nonce = chunk_nonce(&prefix, counter);
        let plain = cipher
            .decrypt(Nonce::from_slice(&nonce), sealed.as_slice())
            .map_err(|_| anyhow::anyhow!("decryption failed (wrong key or corrupt archive)"))?;
        output.write_all(&plain)?;
        counter += 1;
    }
    output.flush()?;
    Ok(())
}

fn chunk_nonce(prefix: &[u8], counter: u64) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[..8].copy_from_slice(&prefix[..8]);
    nonce[8..].copy_from_slice(&counter.to_le_bytes()[..4]);
    nonce
}

fn read_full(file: &mut std::fs::File, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

/// Resolve a backup by name or path inside `root`, so the CLI and the HTTP API
/// agree on what `backup-2026….wba` refers to.
pub fn resolve(root: &Path, name: &str) -> PathBuf {
    let candidate = PathBuf::from(name);
    if candidate.is_absolute() {
        candidate
    } else {
        root.join(name)
    }
}
