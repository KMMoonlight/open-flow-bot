use super::{
    ExecutorConfig, create_inner, git, lock, repo_dir,
    review::{self, DOWNLOAD_LIMIT, Entry, Files},
};
use crate::{
    error::{ApiError, ApiResult},
    executor::ExecutorState,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, Weak},
};
use tokio::sync::{OwnedRwLockReadGuard, RwLock};
use ts_rs::TS;

const MAX_PATHS: usize = 5000;
const MAX_CHANGES: usize = 256;
const MAX_BYTES: u64 = 128 * 1024 * 1024;

type Gates = Mutex<HashMap<PathBuf, Weak<RwLock<()>>>>;
static GATES: LazyLock<Gates> = LazyLock::new(Default::default);
pub(crate) fn gate(cfg: &ExecutorConfig, scope: &str) -> Arc<RwLock<()>> {
    let mut gates = GATES.lock().unwrap_or_else(|e| e.into_inner());
    let key = cfg.workspace_for(&crate::executor::scope_root(scope));
    if let Some(found) = gates.get(&key).and_then(Weak::upgrade) {
        return found;
    }
    gates.retain(|_, v| v.strong_count() > 0);
    let new = Arc::new(RwLock::new(()));
    gates.insert(key, Arc::downgrade(&new));
    new
}
pub(crate) fn writer(cfg: &ExecutorConfig, scope: &str) -> ApiResult<OwnedRwLockReadGuard<()>> {
    gate(cfg, scope)
        .try_read_owned()
        .map_err(|_| ApiError::Conflict("工作区正在恢复，完成后可继续操作".into()))
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Preview {
        scope: String,
        target: String,
    },
    Protect {
        scope: String,
        target: String,
        version: String,
    },
    Apply {
        scope: String,
        target: String,
        version: String,
        backup: String,
    },
    Download {
        scope: String,
        target: String,
        index: usize,
    },
}
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct RecoveryFile {
    pub path: String,
    pub action: String,
    pub untracked: bool,
    pub download_index: Option<usize>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct RecoveryPlan {
    pub target: String,
    pub version: String,
    pub files: Vec<RecoveryFile>,
    pub ignored: usize,
    pub total: usize,
    pub changes: usize,
    pub blocked: Option<String>,
    pub can_prepare: bool,
}
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Protected {
    pub backup: String,
    pub version: String,
    pub changes: usize,
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Download {
    pub name: String,
    pub content: String,
}

struct Live {
    files: Files,
    untracked: BTreeSet<String>,
    ignored: BTreeSet<String>,
    unsupported: bool,
    version: String,
}

fn local_path(root: &Path, name: &str) -> Result<PathBuf> {
    ensure!(review::valid_path(name));
    let path = root.join(name);
    let mut p = root.to_owned();
    for part in name.split('/') {
        p.push(part);
        match p.symlink_metadata() {
            Ok(m) => ensure!(!m.is_symlink(), "symbolic link"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}

fn mode(meta: &std::fs::Metadata) -> Result<String> {
    ensure!(meta.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(meta.nlink() == 1, "shared inode");
        if meta.mode() & 0o100 != 0 {
            return Ok("100755".into());
        }
    }
    Ok("100644".into())
}

async fn paths(cfg: &ExecutorConfig, scope: &str, args: &[&str]) -> Result<BTreeSet<String>> {
    let bytes = git(cfg, scope, args).await?.stdout;
    let mut list = BTreeSet::new();
    for item in bytes.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let item = std::str::from_utf8(item)?;
        if item.starts_with(".worktrees/") {
            continue;
        }
        ensure!(list.len() < 50_000);
        list.insert(item.to_owned());
    }
    Ok(list)
}
async fn live(cfg: &ExecutorConfig, scope: &str) -> Result<Live> {
    let root = cfg.workspace_for(scope);
    ensure!(root.is_dir() && root.canonicalize()? == cfg.workspace_dir.canonicalize()?.join(scope));
    let tracked = paths(cfg, scope, &["ls-files", "-z", "--cached"]).await?;
    let untracked = paths(
        cfg,
        scope,
        &["ls-files", "-z", "--others", "--exclude-standard"],
    )
    .await?;
    let ignored = paths(
        cfg,
        scope,
        &[
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
        ],
    )
    .await?;
    let mut files = Files::new();
    let mut pending = Vec::new();
    let mut unsupported = false;
    let mut total = 0_u64;
    for path in tracked.union(&untracked) {
        if files.len() >= MAX_PATHS {
            unsupported = true;
            break;
        }
        let Ok(absolute) = local_path(&root, path) else {
            unsupported = true;
            continue;
        };
        let meta = match std::fs::symlink_metadata(&absolute) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        let Ok(mode) = mode(&meta) else {
            unsupported = true;
            continue;
        };
        total = total.saturating_add(meta.len());
        if total > MAX_BYTES
            || meta.len() > DOWNLOAD_LIMIT
            || (cfg.snapshots_max_file_mb > 0
                && meta.len() > cfg.snapshots_max_file_mb.saturating_mul(1024 * 1024))
        {
            unsupported = true;
            continue;
        }
        files.insert(
            path.clone(),
            Entry {
                mode,
                size: Some(meta.len()),
                hash: String::new(),
            },
        );
        pending.push((path, absolute));
    }
    for chunk in pending.chunks(48) {
        let mut args = vec!["hash-object", "--no-filters", "--"];
        for (_, file) in chunk {
            args.push(file.to_str().context("invalid filename")?);
        }
        let hashes = git(cfg, scope, &args).await?.stdout;
        let names = std::str::from_utf8(&hashes)?.lines().collect::<Vec<_>>();
        ensure!(names.len() == chunk.len());
        for ((path, _), hash) in chunk.iter().zip(names) {
            files.get_mut(*path).context("path changed")?.hash = hash.into();
        }
    }
    let mut sum = Sha256::new();
    for (name, item) in &files {
        sum.update(serde_json::to_vec(&(
            name, &item.hash, &item.mode, item.size,
        ))?);
    }
    sum.update(serde_json::to_vec(&ignored)?);
    Ok(Live {
        files,
        untracked,
        ignored,
        unsupported,
        version: format!("{:x}", sum.finalize()),
    })
}

fn version(id: &str, live: &Live, head: &str) -> String {
    format!(
        "{:x}",
        Sha256::digest(format!("{id}:{}:{head}", live.version))
    )
}

async fn retained_files(cfg: &ExecutorConfig, scope: &str, id: &str) -> Result<(Files, bool)> {
    ensure!(
        review::retained(cfg, scope, Some(id)).await,
        "snapshot retired"
    );
    let (files, partial) = review::manifest(cfg, scope, id, None).await?;
    let tag = review::git(cfg, scope, &["show", "-s", "--format=%b", id])
        .await?
        .stdout;
    let valid = !partial
        && String::from_utf8_lossy(&tag).trim_end().lines().last() == Some("Wency-Coverage: full");
    Ok((files, valid))
}
fn supported(files: &Files) -> bool {
    files.len() <= MAX_PATHS
        && files
            .values()
            .all(|f| f.regular() && f.size.is_some_and(|n| n <= DOWNLOAD_LIMIT))
        && files.values().filter_map(|e| e.size).sum::<u64>() <= MAX_BYTES
}
fn can_download(name: &str, item: &Entry) -> bool {
    !crate::services::review::restricted(name)
        && item.regular()
        && item.size.is_some_and(|n| n <= DOWNLOAD_LIMIT)
}

async fn room_for_backup(
    cfg: &ExecutorConfig,
    scope: &str,
    target: &str,
    live: &Live,
) -> Result<bool> {
    if cfg.snapshots_max_count > 0 {
        let depth = git(
            cfg,
            scope,
            &["rev-list", "--count", &format!("{target}..HEAD")],
        )
        .await?
        .stdout;
        let newer = std::str::from_utf8(&depth)?.trim().parse::<usize>()?;
        if newer.saturating_add(2) > cfg.snapshots_max_count {
            return Ok(false);
        }
    }
    let cap = cfg.snapshots_max_total_mb.saturating_mul(1024 * 1024);
    if cap > 0 {
        let stored = super::store_bytes(cfg, scope).await?;
        let reserve = live.files.values().fold(16_384_u64, |n, f| {
            n.saturating_add(f.size.unwrap_or(0)).saturating_add(8192)
        });
        if stored.saturating_add(reserve) > cap {
            return Ok(false);
        }
    }
    Ok(true)
}
fn plan(
    cfg: &ExecutorConfig,
    scope: &str,
    target: &str,
    old: &Live,
    head: &str,
    wanted: &Files,
    complete: bool,
) -> Result<RecoveryPlan> {
    let root = cfg.workspace_for(scope);
    let mut blocked = if !complete {
        Some("coverage")
    } else if old.unsupported || !supported(wanted) {
        Some("limits")
    } else {
        None
    };
    let mut files = vec![];
    let mut paths = HashMap::new();
    for (idx, (name, file)) in wanted.iter().enumerate() {
        if can_download(name, file) {
            paths.insert(name, idx);
        }
    }
    let names: BTreeSet<_> = old.files.keys().chain(wanted.keys()).collect();
    let total = names.len();
    let mut changes = 0;
    for name in names {
        let before = old.files.get(name);
        let after = wanted.get(name);
        let action = match (before, after) {
            (Some(_), None) => "remove",
            (None, Some(_)) => "restore",
            (Some(a), Some(b)) if a != b => "overwrite",
            _ => "unchanged",
        };
        if action != "unchanged" {
            changes += 1;
            if old.ignored.contains(name)
                || local_path(&root, name).is_err()
                || root.join(name).is_dir()
                || (before.is_none() && root.join(name).try_exists().unwrap_or(true))
                || crate::services::review::restricted(name)
            {
                blocked = Some("protected");
            }
        }
        if files.len() < MAX_PATHS {
            files.push(RecoveryFile {
                path: name.clone(),
                action: action.into(),
                untracked: old.untracked.contains(name),
                download_index: paths.get(name).copied(),
            });
        }
    }
    files.sort_by_key(|f| f.action == "unchanged");
    if total > MAX_PATHS || changes > MAX_CHANGES {
        blocked = Some("limits");
    }
    if changes == 0 && blocked.is_none() {
        blocked = Some("identical");
    }
    Ok(RecoveryPlan {
        target: target.into(),
        version: version(target, old, head),
        files,
        total,
        changes,
        ignored: old.ignored.len(),
        can_prepare: blocked.is_none(),
        blocked: blocked.map(str::to_owned),
    })
}

async fn blob(cfg: &ExecutorConfig, scope: &str, item: &Entry) -> Result<Vec<u8>> {
    ensure!(item.regular() && item.size.is_some_and(|n| n <= DOWNLOAD_LIMIT));
    let bytes = review::git(cfg, scope, &["cat-file", "blob", &item.hash])
        .await?
        .stdout;
    ensure!(Some(bytes.len() as u64) == item.size);
    Ok(bytes)
}

struct Edit {
    name: String,
    previous: Option<Vec<u8>>,
    was_executable: bool,
    next: Option<Vec<u8>>,
    executable: bool,
}

fn replace(root: &Path, edit: Edit) -> Result<()> {
    use std::io::Write;
    let path = local_path(root, &edit.name)?;
    let check = || -> Result<()> {
        ensure!(local_path(root, &edit.name)? == path);
        if let Some(bytes) = &edit.previous {
            let meta = path.symlink_metadata()?;
            ensure!((mode(&meta)? == "100755") == edit.was_executable);
            ensure!(
                meta.len() as usize == bytes.len()
                    && crate::executor::guard::read(&path)? == *bytes,
                "file changed"
            );
        } else {
            ensure!(!path.try_exists()?);
        }
        Ok(())
    };
    check()?;
    if let Some(data) = edit.next {
        let parent = path.parent().context("parent")?;
        std::fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(&data)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let access = if edit.previous.is_some() {
                path.symlink_metadata()?.permissions().mode() & 0o777
            } else {
                0o600
            };
            let bits = if edit.executable {
                access | 0o100
            } else {
                access & !0o111
            };
            temp.as_file()
                .set_permissions(std::fs::Permissions::from_mode(bits))?;
        }
        temp.as_file().sync_all()?;
        check()?;
        if edit.previous.is_none() {
            temp.persist_noclobber(&path)?;
        } else {
            temp.persist(&path)?;
        }
    } else {
        std::fs::remove_file(&path)?;
    }
    Ok(())
}

async fn apply(
    cfg: &ExecutorConfig,
    scope: &str,
    plan: &RecoveryPlan,
    old: &Live,
    wanted: &Files,
) -> Result<()> {
    let mut edits = vec![];
    for row in plan.files.iter().filter(|r| r.action != "unchanged") {
        let before = old.files.get(&row.path);
        let after = wanted.get(&row.path);
        let previous = if let Some(v) = before {
            Some(blob(cfg, scope, v).await?)
        } else {
            None
        };
        let next = if let Some(v) = after {
            Some(blob(cfg, scope, v).await?)
        } else {
            None
        };
        edits.push(Edit {
            name: row.path.clone(),
            previous,
            was_executable: before.is_some_and(|v| v.mode == "100755"),
            next,
            executable: after.is_some_and(|v| v.mode == "100755"),
        });
    }
    ensure!(edits.len() == plan.changes);
    let now = live(cfg, scope).await?;
    ensure!(
        !now.unsupported && now.version == old.version,
        "workspace changed"
    );
    let root = cfg.workspace_for(scope);
    tokio::task::spawn_blocking(move || -> Result<()> {
        edits.sort_by_key(|v| v.next.is_none());
        for edit in edits {
            replace(&root, edit)?;
        }
        Ok(())
    })
    .await??;
    git(cfg, scope, &["read-tree", "--reset", &plan.target]).await?;
    let after = live(cfg, scope).await?;
    ensure!(
        !after.unsupported && &after.files == wanted && after.ignored == old.ignored,
        "verification failed"
    );
    Ok(())
}

pub(crate) async fn run(state: &ExecutorState, request: Operation) -> Result<Value> {
    let cfg = &state.config;
    let (scope, target) = match &request {
        Operation::Preview { scope, target }
        | Operation::Protect { scope, target, .. }
        | Operation::Apply { scope, target, .. }
        | Operation::Download { scope, target, .. } => (scope.as_str(), target.as_str()),
    };
    ensure!(cfg.snapshots_enabled && crate::executor::scope_root(scope) == scope);
    let repo = repo_dir(cfg, scope);
    ensure!(
        repo.canonicalize()?
            == cfg
                .snapshots_dir
                .canonicalize()?
                .join(scope)
                .join("repo.git")
    );
    let _git = lock(scope).await;
    let (wanted, complete) = retained_files(cfg, scope, target).await?;
    if let Operation::Download { index, .. } = &request {
        let (name, entry) = wanted.iter().nth(*index).context("missing path")?;
        ensure!(can_download(name, entry));
        return Ok(json!(Download {
            name: name.rsplit('/').next().context("name")?.to_owned(),
            content: STANDARD.encode(blob(cfg, scope, entry).await?)
        }));
    }
    let exclusive = gate(cfg, scope).try_write_owned().ok();
    let has_writer = exclusive.is_none();
    let preview = matches!(request, Operation::Preview { .. });
    let _exclusive = if preview {
        drop(exclusive);
        None
    } else {
        exclusive
    };
    let busy = has_writer
        || state.processes.has_running(scope).await
        || crate::executor::workbench::busy(scope).await;
    if !preview {
        ensure!(!busy, "workspace busy");
    }
    let head = review::oid(cfg, scope, "HEAD").await?;
    let old = match live(cfg, scope).await {
        Ok(l) => l,
        Err(_) if preview => {
            let files = wanted
                .iter()
                .enumerate()
                .take(MAX_PATHS)
                .map(|(idx, (name, entry))| RecoveryFile {
                    path: name.clone(),
                    action: "snapshot".into(),
                    untracked: false,
                    download_index: can_download(name, entry).then_some(idx),
                })
                .collect();
            return Ok(json!(RecoveryPlan {
                target: target.into(),
                version: String::new(),
                files,
                ignored: 0,
                total: wanted.len(),
                changes: 0,
                blocked: Some("unavailable".into()),
                can_prepare: false
            }));
        }
        Err(e) => return Err(e),
    };
    let mut data = plan(cfg, scope, target, &old, &head, &wanted, complete)?;
    if busy {
        data.blocked = Some("busy".into());
        data.can_prepare = false;
    } else if data.can_prepare
        && !matches!(request, Operation::Apply { .. })
        && !room_for_backup(cfg, scope, target, &old).await?
    {
        data.blocked = Some("capacity".into());
        data.can_prepare = false;
    }
    let label = format!("恢复保护副本 · {target}");
    match &request {
        Operation::Preview { .. } => Ok(json!(data)),
        Operation::Protect {
            version: expected, ..
        } => {
            ensure!(data.can_prepare && data.version == *expected);
            let (copy, coverage) = create_inner(cfg, scope, &label, true).await?;
            let backup = copy.context("protection unavailable")?.id;
            let (backed, valid) = retained_files(cfg, scope, &backup).await?;
            ensure!(
                valid && !coverage.partial && coverage.omitted.is_empty() && backed == old.files,
                "incomplete protection"
            );
            ensure!(
                review::retained(cfg, scope, Some(target)).await,
                "retention limit"
            );
            let fresh = live(cfg, scope).await?;
            ensure!(!fresh.unsupported && fresh.version == old.version);
            Ok(json!(Protected {
                version: version(target, &fresh, &backup),
                backup,
                changes: data.changes
            }))
        }
        Operation::Apply {
            version: expected,
            backup,
            ..
        } => {
            ensure!(
                data.can_prepare
                    && data.version == *expected
                    && *backup == head
                    && backup != target
            );
            let (backed, valid) = retained_files(cfg, scope, backup).await?;
            let message = review::git(cfg, scope, &["show", "-s", "--format=%s", backup])
                .await?
                .stdout;
            ensure!(
                valid
                    && backed == old.files
                    && String::from_utf8_lossy(&message).trim_end() == label
            );
            let ok = apply(cfg, scope, &data, &old, &wanted).await;
            if let Err(e) = &ok {
                tracing::warn!(%e,"recovery incomplete; original backup retained");
            }
            Ok(
                json!({"restored":ok.is_ok(),"backup":backup,"target":target,"changes":data.changes}),
            )
        }
        Operation::Download { .. } => unreachable!(),
    }
}
