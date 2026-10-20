use std::path::PathBuf;
use std::process::Output;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Serialize;
use tokio::process::Command;

use super::ExecutorConfig;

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

fn repo_dir(config: &ExecutorConfig, scope: &str) -> PathBuf {
    config.snapshots_for(scope).join("repo.git")
}

async fn git(config: &ExecutorConfig, scope: &str, args: &[&str]) -> Result<Output> {
    let output = Command::new("git")
        .arg("--git-dir")
        .arg(repo_dir(config, scope))
        .arg("--work-tree")
        .arg(config.workspace_for(scope))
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
    let repo = repo_dir(config, scope);
    if repo.join("HEAD").exists() {
        return Ok(());
    }
    tokio::fs::create_dir_all(config.snapshots_for(scope)).await?;
    tokio::fs::create_dir_all(config.workspace_for(scope)).await?;
    let output = Command::new("git")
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
    // Create a baseline commit so "no changes" is a well-defined state.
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
    ensure_repo(config, scope).await?;
    git(config, scope, &["add", "-A"]).await?;

    let diff = Command::new("git")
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
    if !has_changes && !allow_empty {
        return Ok(None);
    }

    let label = if label.trim().is_empty() {
        "snapshot"
    } else {
        label.trim()
    };
    if allow_empty {
        git(
            config,
            scope,
            &["commit", "--allow-empty", "--no-gpg-sign", "-m", label],
        )
        .await?;
    } else {
        git(config, scope, &["commit", "--no-gpg-sign", "-m", label]).await?;
    }
    let id = String::from_utf8_lossy(&git(config, scope, &["rev-parse", "HEAD"]).await?.stdout)
        .trim()
        .to_string();
    Ok(Some(Snapshot {
        id,
        label: label.to_string(),
        created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    }))
}

pub async fn list(config: &ExecutorConfig, scope: &str, limit: usize) -> Result<Vec<Snapshot>> {
    if !config.snapshots_enabled {
        return Ok(vec![]);
    }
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

pub async fn restore(config: &ExecutorConfig, scope: &str, id: &str) -> Result<Snapshot> {
    if !config.snapshots_enabled {
        bail!("snapshots are disabled");
    }
    let id = id.trim();
    if id.len() < 7 || id.len() > 64 || !id.chars().all(|value| value.is_ascii_hexdigit()) {
        bail!("invalid snapshot id");
    }
    ensure_repo(config, scope).await?;
    let verify = format!("{id}^{{commit}}");
    let resolved = String::from_utf8_lossy(
        &git(config, scope, &["rev-parse", "--verify", verify.as_str()])
            .await?
            .stdout,
    )
    .trim()
    .to_string();
    let label = String::from_utf8_lossy(
        &git(config, scope, &["show", "-s", "--format=%s", &resolved])
            .await?
            .stdout,
    )
    .trim()
    .to_string();
    let created_at = String::from_utf8_lossy(
        &git(config, scope, &["show", "-s", "--format=%cI", &resolved])
            .await?
            .stdout,
    )
    .trim()
    .to_string();

    git(config, scope, &["checkout", "-f", &resolved, "--", "."]).await?;
    // Remove files that did not exist in the snapshot, but keep ignored files.
    git(config, scope, &["clean", "-fd"]).await?;
    Ok(Snapshot {
        id: resolved,
        label,
        created_at,
    })
}

/// Drop snapshots older than `before` (RFC3339). Git can only forget older
/// commits safely by marking the oldest retained commit as shallow, then
/// pruning unreachable objects. Retained snapshot ids stay stable.
pub async fn prune(
    config: &ExecutorConfig,
    scope: &str,
    before: &chrono::DateTime<chrono::Utc>,
) -> Result<serde_json::Value> {
    if !config.snapshots_enabled {
        return Ok(serde_json::json!({"scope": scope, "pruned": 0, "remaining": 0}));
    }
    let repo = repo_dir(config, scope);
    if !repo.join("HEAD").exists() {
        return Ok(serde_json::json!({"scope": scope, "pruned": 0, "remaining": 0}));
    }
    let cutoff = before.timestamp();
    let output = git(
        config,
        scope,
        &["rev-list", "--reverse", "--timestamp", "HEAD"],
    )
    .await?;
    let commits: Vec<(i64, String)> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let timestamp = parts.next()?.parse::<i64>().ok()?;
            let id = parts.next()?.to_string();
            Some((timestamp, id))
        })
        .collect();
    let total = commits.len();
    let keep_from = commits
        .iter()
        .position(|(timestamp, _)| *timestamp >= cutoff);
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
    let dir = config.snapshots_for(scope);
    if !dir.exists() {
        return Ok(false);
    }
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
