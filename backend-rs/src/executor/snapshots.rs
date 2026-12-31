use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Serialize;
use tokio::process::Command;
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

use super::ExecutorConfig;
pub(crate) mod recovery;
pub(crate) mod review;

#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    pub id: String,
    pub label: String,
    pub created_at: String,
}

static RISKY_SHELL: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(^|[\s;|&])rm(\s|$)",
        r"(^|[\s;|&])rmdir(\s|$)",
        r"(^|[\s;|&])mv(\s|$)",
        r"(^|[\s;|&])cp(\s|$)",
        r"(^|[\s;|&])truncate(\s|$)",
        r"(^|[\s;|&])dd(\s|$)",
        r"(^|[\s;|&])unlink(\s|$)",
        r"(^|[\s;|&])sed\s+[^;\n]*\s-i",
        r"(^|[\s;|&])perl\s+[^;\n]*\s-pi",
        r"(^|[\s;|&])find\s+[^;\n]*-delete",
        r">\s*[^&|]",
        r"\bgit\s+(reset\s+--hard|clean\s+-[a-z]*f|checkout\s+--)",
    ]
    .into_iter()
    .map(|pattern| Regex::new(pattern).expect("valid snapshot risk regex"))
    .collect()
});

pub fn is_risky_shell(command: &str) -> bool {
    RISKY_SHELL.iter().any(|pattern| pattern.is_match(command))
}

pub async fn lock(scope: &str) -> OwnedMutexGuard<()> {
    let lock = {
        let map = SNAPSHOT_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
        let mut map = map.lock().unwrap_or_else(|error| error.into_inner());
        map.entry(scope.to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    };
    lock.lock_owned().await
}

static SNAPSHOT_LOCKS: OnceLock<Mutex<HashMap<String, Arc<AsyncMutex<()>>>>> = OnceLock::new();

fn info_exclude(config: &ExecutorConfig, scope: &str) -> PathBuf {
    repo_dir(config, scope).join("info").join("exclude")
}

async fn write_exclude(
    config: &ExecutorConfig,
    scope: &str,
    workspace: &Path,
) -> Result<(review::Coverage, HashSet<Vec<u8>>)> {
    let mut patterns = String::from(".worktrees/\n");
    let mut excluded = HashSet::new();
    let mut coverage = review::Coverage::default();
    if config.snapshots_max_file_mb > 0 {
        let limit = config.snapshots_max_file_mb.saturating_mul(1024 * 1024);
        let mut stack = vec![workspace.to_path_buf()];
        let mut seen = 0usize;
        while let Some(directory) = stack.pop() {
            let mut entries = match tokio::fs::read_dir(&directory).await {
                Ok(entries) => entries,
                Err(_) => {
                    coverage.partial = true;
                    continue;
                }
            };
            while let Some(entry) = entries.next_entry().await.unwrap_or_else(|_| {
                coverage.partial = true;
                None
            }) {
                if seen >= 50_000 {
                    coverage.partial = true;
                    break;
                }
                seen += 1;
                let name = entry.file_name();
                if name == ".git" || name == ".worktrees" {
                    continue;
                }
                let Ok(file_type) = entry.file_type().await else {
                    coverage.partial = true;
                    continue;
                };
                if file_type.is_dir() {
                    stack.push(entry.path());
                    continue;
                }
                if !file_type.is_file() {
                    continue;
                }
                let Ok(metadata) = entry.metadata().await else {
                    coverage.partial = true;
                    continue;
                };
                if metadata.len() <= limit {
                    continue;
                }
                let entry_path = entry.path();
                let Ok(relative) = entry_path.strip_prefix(workspace) else {
                    continue;
                };
                excluded.insert(relative.as_os_str().as_encoded_bytes().to_vec());
                let relative = relative.to_string_lossy();
                coverage.omit(&relative, metadata.len());
                if relative.contains('\n') || relative.is_empty() {
                    continue;
                }
                patterns.push('/');
                for ch in relative.chars() {
                    if matches!(ch, '\\' | '[' | ']' | '*' | '?' | ' ') {
                        patterns.push('\\');
                    }
                    patterns.push(ch);
                }
                patterns.push('\n');
            }
            if seen >= 50_000 {
                coverage.partial = true;
                break;
            }
        }
    }
    let path = info_exclude(config, scope);
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(path, patterns).await?;
    Ok((coverage, excluded))
}

fn repo_dir(config: &ExecutorConfig, scope: &str) -> PathBuf {
    config.snapshots_for(scope).join("repo.git")
}

fn snapshot_command() -> Command {
    let mut command = Command::new("git");
    super::runner::local_child_env(&mut command);
    command.args([
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
    ]);
    command
}

async fn git(config: &ExecutorConfig, scope: &str, args: &[&str]) -> Result<Output> {
    git_command(config, scope, args, true).await
}

async fn git_command(
    config: &ExecutorConfig,
    scope: &str,
    args: &[&str],
    workspace: bool,
) -> Result<Output> {
    let mut command = snapshot_command();
    command.arg("--git-dir").arg(repo_dir(config, scope));
    if workspace {
        command.arg("--work-tree").arg(config.workspace_for(scope));
    }
    let output = command
        .args(args)
        .env("GIT_AUTHOR_NAME", "personal-agent")
        .env("GIT_AUTHOR_EMAIL", "personal-agent@localhost")
        .env("GIT_COMMITTER_NAME", "personal-agent")
        .env("GIT_COMMITTER_EMAIL", "personal-agent@localhost")
        .output()
        .await
        .context("run git")?;
    if !output.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output)
}

async fn ensure_repo(config: &ExecutorConfig, scope: &str) -> Result<()> {
    super::guard::scoped_root(&config.workspace_dir, scope)?;
    super::guard::scoped_root(&config.snapshots_dir, scope)?;
    let repo = repo_dir(config, scope);
    if repo.join("HEAD").exists() {
        return Ok(());
    }
    tokio::fs::create_dir_all(config.snapshots_for(scope)).await?;
    tokio::fs::create_dir_all(config.workspace_for(scope)).await?;
    let output = snapshot_command()
        .arg("init")
        .arg("--bare")
        .arg(&repo)
        .output()
        .await
        .context("run git init")?;
    if !output.status.success() {
        bail!(
            "git init: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    git(config, scope, &["commit", "--allow-empty", "-m", "initial"]).await?;
    Ok(())
}

pub async fn create(
    config: &ExecutorConfig,
    scope: &str,
    label: &str,
    allow_empty: bool,
) -> Result<Option<Snapshot>> {
    if !config.snapshots_enabled {
        return Ok(None);
    }
    let _guard = lock(scope).await;
    Ok(create_inner(config, scope, label, allow_empty).await?.0)
}

async fn create_inner(
    config: &ExecutorConfig,
    scope: &str,
    label: &str,
    allow_empty: bool,
) -> Result<(Option<Snapshot>, review::Coverage)> {
    ensure_repo(config, scope).await?;
    let (coverage, excluded) = write_exclude(config, scope, &config.workspace_for(scope)).await?;
    let mut pathspec = Vec::new();
    if !excluded.is_empty() {
        let visible = git(
            config,
            scope,
            &[
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "-z",
            ],
        )
        .await?;
        for path in visible.stdout.split(|b| *b == 0) {
            if excluded.contains(path) {
                pathspec.extend_from_slice(b":(top,literal,exclude)");
                pathspec.extend_from_slice(path);
                pathspec.push(0);
            }
        }
    }
    if pathspec.is_empty() {
        git(config, scope, &["add", "-A"]).await?;
    } else {
        let paths = tempfile::NamedTempFile::new_in(repo_dir(config, scope))?.into_temp_path();
        tokio::fs::write(&paths, pathspec).await?;
        let spec = format!("--pathspec-from-file={}", paths.display());
        git(config, scope, &["add", "-A", &spec, "--pathspec-file-nul"]).await?;
    }

    let diff = snapshot_command()
        .arg("--git-dir")
        .arg(repo_dir(config, scope))
        .arg("--work-tree")
        .arg(config.workspace_for(scope))
        .args(["diff", "--cached", "--quiet", "HEAD"])
        .status()
        .await
        .context("run git diff")?;
    let has_changes = match diff.code() {
        Some(0) => false,
        Some(1) => true,
        _ => bail!("git diff failed"),
    };
    let partial = coverage.partial || !coverage.omitted.is_empty();
    let tag = if partial {
        "Wency-Coverage: partial"
    } else {
        "Wency-Coverage: full"
    };
    if !has_changes && !allow_empty {
        let previous = git(config, scope, &["log", "-1", "--format=%b"])
            .await?
            .stdout;
        let previous = String::from_utf8_lossy(&previous);
        if previous.trim_end().lines().last() == Some(tag) {
            return Ok((None, coverage));
        }
    }
    let label = if label.trim().is_empty() {
        "snapshot"
    } else {
        label.trim()
    };
    git(
        config,
        scope,
        &[
            "commit",
            "--allow-empty",
            "--no-gpg-sign",
            "-m",
            label,
            "-m",
            tag,
        ],
    )
    .await?;
    enforce_limits(config, scope).await?;
    let id = String::from_utf8_lossy(&git(config, scope, &["rev-parse", "HEAD"]).await?.stdout)
        .trim()
        .to_string();
    Ok((
        Some(Snapshot {
            id,
            label: label.to_string(),
            created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        }),
        coverage,
    ))
}

async fn commit_count(config: &ExecutorConfig, scope: &str) -> Result<usize> {
    let output = git(config, scope, &["rev-list", "--count", "HEAD"]).await?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .unwrap_or(0))
}

async fn store_bytes(config: &ExecutorConfig, scope: &str) -> Result<u64> {
    let output = git(config, scope, &["count-objects", "-v"]).await?;
    let mut kib = 0u64;
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if matches!(key.trim(), "size" | "size-pack") {
            kib += value.trim().parse::<u64>().unwrap_or(0);
        }
    }
    Ok(kib.saturating_mul(1024))
}

async fn enforce_limits(config: &ExecutorConfig, scope: &str) -> Result<()> {
    if !config.snapshots_enabled {
        return Ok(());
    }
    let count = commit_count(config, scope).await?;
    if config.snapshots_max_count > 0 && count > config.snapshots_max_count {
        prune_keep_inner(config, scope, config.snapshots_max_count).await?;
    }
    let cap = config.snapshots_max_total_mb.saturating_mul(1024 * 1024);
    if cap == 0 {
        return Ok(());
    }
    loop {
        if store_bytes(config, scope).await? <= cap {
            return Ok(());
        }
        let count = commit_count(config, scope).await?;
        if count <= 1 {
            return Ok(());
        }
        let remaining = prune_keep_inner(config, scope, count - 1).await?;
        let remaining = remaining
            .get("remaining")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        if remaining >= count {
            return Ok(());
        }
    }
}

pub async fn list(config: &ExecutorConfig, scope: &str, limit: usize) -> Result<Vec<Snapshot>> {
    if !config.snapshots_enabled {
        return Ok(vec![]);
    }
    let _guard = lock(scope).await;
    list_inner(config, scope, limit).await
}

async fn list_inner(config: &ExecutorConfig, scope: &str, limit: usize) -> Result<Vec<Snapshot>> {
    ensure_repo(config, scope).await?;
    let limit = limit.clamp(1, 200).to_string();
    let output = git(
        config,
        scope,
        &["log", "--format=%H%x1f%s%x1f%cI", "-n", limit.as_str()],
    )
    .await?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut snapshots = vec![];
    for line in text.lines() {
        let mut parts = line.split('\u{1f}');
        let Some(id) = parts.next() else { continue };
        let Some(label) = parts.next() else { continue };
        let Some(created_at) = parts.next() else {
            continue;
        };
        snapshots.push(Snapshot {
            id: id.to_string(),
            label: label.to_string(),
            created_at: created_at.to_string(),
        });
    }
    Ok(snapshots)
}

pub async fn diff(config: &ExecutorConfig, scope: &str, id: &str) -> Result<serde_json::Value> {
    if !config.snapshots_enabled {
        bail!("snapshots are disabled");
    }
    let id = id.trim();
    if id.len() < 7 || id.len() > 64 || !id.chars().all(|value| value.is_ascii_hexdigit()) {
        bail!("invalid snapshot id");
    }
    let _guard = lock(scope).await;
    ensure_repo(config, scope).await?;
    let verify = format!("{id}^{{commit}}");
    let resolved = String::from_utf8_lossy(
        &git(config, scope, &["rev-parse", "--verify", verify.as_str()])
            .await?
            .stdout,
    )
    .trim()
    .to_string();
    anyhow::ensure!(
        review::retained(config, scope, Some(&resolved)).await,
        "snapshot unavailable"
    );
    let stat = String::from_utf8_lossy(
        &git(
            config,
            scope,
            &[
                "show",
                "--stat",
                "--oneline",
                "--no-renames",
                "--no-color",
                &resolved,
            ],
        )
        .await?
        .stdout,
    )
    .to_string();
    let names = git(
        config,
        scope,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--name-only",
            "-z",
            &resolved,
            "--",
        ],
    )
    .await?
    .stdout;
    let mut truncated = false;
    let mut allowed = Vec::new();
    for raw in names.split(|&b| b == 0).filter(|v| !v.is_empty()) {
        match std::str::from_utf8(raw) {
            Ok(name) if review::valid_path(name) && !crate::services::review::restricted(name) => {
                allowed.push(name)
            }
            _ => truncated = true,
        }
    }
    let mut diff = String::new();
    let mut remaining = 200_000;
    for chunk in allowed.chunks(48) {
        let mut args = vec![
            "--literal-pathspecs",
            "diff",
            "--no-renames",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            &resolved,
            "--",
        ];
        args.extend_from_slice(chunk);
        let raw = git(config, scope, &args).await?.stdout;
        let text = crate::services::redact::redact(&String::from_utf8_lossy(&raw));
        let mut chars = text.chars();
        diff.extend(chars.by_ref().take(remaining));
        if chars.next().is_some() {
            truncated = true;
            break;
        }
        remaining = remaining.saturating_sub(text.chars().count());
    }
    let untracked = String::from_utf8_lossy(
        &git(
            config,
            scope,
            &["status", "--porcelain", "--untracked-files=all"],
        )
        .await?
        .stdout,
    )
    .lines()
    .filter_map(|line| line.strip_prefix("?? ").map(str::to_string))
    .take(200)
    .collect::<Vec<_>>();
    Ok(serde_json::json!({
        "id": resolved,
        "stat": stat.chars().take(20_000).collect::<String>(),
        "diff": diff,
        "truncated": truncated,
        "untracked": untracked,
    }))
}

pub async fn prune(
    config: &ExecutorConfig,
    scope: &str,
    before: &chrono::DateTime<chrono::Utc>,
) -> Result<serde_json::Value> {
    if !config.snapshots_enabled {
        return Ok(serde_json::json!({"scope": scope, "pruned": 0, "remaining": 0}));
    }
    let _guard = lock(scope).await;
    if config.snapshots_for(scope).exists() {
        super::guard::scoped_root(&config.snapshots_dir, scope)?;
    }
    prune_inner(config, scope, before).await
}

async fn snapshot_commits(config: &ExecutorConfig, scope: &str) -> Result<Vec<(i64, String)>> {
    let repo = repo_dir(config, scope);
    if !repo.join("HEAD").exists() {
        return Ok(vec![]);
    }
    let output = git(
        config,
        scope,
        &["rev-list", "--reverse", "--timestamp", "HEAD"],
    )
    .await?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let timestamp = parts.next()?.parse::<i64>().ok()?;
            let id = parts.next()?.to_string();
            Some((timestamp, id))
        })
        .collect())
}

async fn prune_inner(
    config: &ExecutorConfig,
    scope: &str,
    before: &chrono::DateTime<chrono::Utc>,
) -> Result<serde_json::Value> {
    let commits = snapshot_commits(config, scope).await?;
    if commits.is_empty() {
        return Ok(serde_json::json!({"scope": scope, "pruned": 0, "remaining": 0}));
    }
    let cutoff = before.timestamp();
    let keep_from = commits
        .iter()
        .position(|(timestamp, _)| *timestamp >= cutoff);
    prune_from(config, scope, &commits, keep_from).await
}

async fn prune_keep_inner(
    config: &ExecutorConfig,
    scope: &str,
    keep: usize,
) -> Result<serde_json::Value> {
    let commits = snapshot_commits(config, scope).await?;
    if commits.is_empty() {
        return Ok(serde_json::json!({"scope": scope, "pruned": 0, "remaining": 0}));
    }
    let keep_from = commits.len().checked_sub(keep);
    prune_from(config, scope, &commits, keep_from).await
}

async fn prune_from(
    config: &ExecutorConfig,
    scope: &str,
    commits: &[(i64, String)],
    keep_from: Option<usize>,
) -> Result<serde_json::Value> {
    let repo = repo_dir(config, scope);
    let total = commits.len();
    match keep_from {
        None => {
            tokio::fs::remove_dir_all(config.snapshots_for(scope))
                .await
                .map_err(|error| anyhow::anyhow!("remove snapshots: {error}"))?;
            Ok(serde_json::json!({
                "scope": scope,
                "pruned": total,
                "remaining": 0,
                "removed": true,
            }))
        }
        Some(0) => Ok(serde_json::json!({
            "scope": scope,
            "pruned": 0,
            "remaining": total,
            "removed": false,
        })),
        Some(index) => {
            let boundary = &commits[index].1;
            let shallow_path = repo.join("shallow");
            let mut shallow = tokio::fs::read_to_string(&shallow_path)
                .await
                .unwrap_or_default();
            if !shallow.lines().any(|line| line.trim() == boundary) {
                if !shallow.is_empty() && !shallow.ends_with('\n') {
                    shallow.push('\n');
                }
                shallow.push_str(boundary);
                shallow.push('\n');
                tokio::fs::write(&shallow_path, shallow).await?;
            }
            git(config, scope, &["gc", "--prune=now", "--quiet"]).await?;
            let remaining = String::from_utf8_lossy(
                &git(config, scope, &["rev-list", "--count", "HEAD"])
                    .await?
                    .stdout,
            )
            .trim()
            .parse::<usize>()
            .unwrap_or(total - index);
            Ok(serde_json::json!({
                "scope": scope,
                "pruned": total.saturating_sub(remaining),
                "remaining": remaining,
                "removed": false,
            }))
        }
    }
}

pub async fn purge(config: &ExecutorConfig, scope: &str) -> Result<bool> {
    let _guard = lock(scope).await;
    let dir = config.snapshots_for(scope);
    if !dir.exists() {
        return Ok(false);
    }
    let dir = super::guard::scoped_root(&config.snapshots_dir, scope)?;
    tokio::fs::remove_dir_all(&dir)
        .await
        .map_err(|error| anyhow::anyhow!("remove snapshots: {error}"))?;
    Ok(true)
}

pub async fn auto_snapshot(
    config: &ExecutorConfig,
    scope: &str,
    label: &str,
) -> Result<Option<Snapshot>> {
    create(config, scope, label, false).await
}
