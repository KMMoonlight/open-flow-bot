//! Git worktree management for isolated subagents.
//!
//! Worktrees live at `<workspace>/.worktrees/<name>` and are created from the
//! user's workspace HEAD. They are deliberately *not* a security boundary:
//! the sandbox still mounts only the user's workspace, but each subagent gets
//! its own checkout and branch so concurrent children do not fight over the
//! same files. Everything here fails soft: when the workspace is not a git
//! repository (or git is missing), callers fall back to the shared workspace.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use tokio::process::Command;

use super::ExecutorConfig;

pub const WORKTREES_DIR: &str = ".worktrees";

#[derive(Clone, Debug, Serialize)]
pub struct WorktreeInfo {
    /// Workspace-relative path, e.g. `.worktrees/subagent-<run>`.
    pub path: String,
    pub branch: String,
    pub base: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorktreeStatus {
    pub path: String,
    pub branch: String,
    pub commits: i64,
    pub dirty: bool,
}

fn validate_name(name: &str) -> Result<()> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|value| value.is_ascii_alphanumeric() || value == '-' || value == '_');
    if !valid {
        bail!("invalid worktree name");
    }
    Ok(())
}

fn worktree_path(root: &Path, name: &str) -> PathBuf {
    root.join(WORKTREES_DIR).join(name)
}

async fn git(root: &Path, args: &[&str]) -> Result<std::process::Output> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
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

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Create `<workspace>/.worktrees/<name>` on a new branch. Returns an error
/// when the workspace is not a git work tree or has no commit yet, which
/// callers treat as "use the shared workspace".
pub async fn create(config: &ExecutorConfig, scope: &str, name: &str) -> Result<WorktreeInfo> {
    validate_name(name)?;
    let root = config.workspace_for(scope);
    tokio::fs::create_dir_all(&root)
        .await
        .with_context(|| format!("create workspace {}", root.display()))?;
    git(&root, &["rev-parse", "--is-inside-work-tree"]).await?;
    let base = stdout(&git(&root, &["rev-parse", "HEAD"]).await?);
    if base.is_empty() {
        bail!("workspace repository has no commits");
    }
    let path = worktree_path(&root, name);
    if tokio::fs::try_exists(&path).await.unwrap_or(false) {
        bail!("worktree already exists");
    }
    let branch = format!("wency-subagent/{name}");
    let branch_arg = branch.clone();
    let path_arg = path.to_string_lossy().to_string();
    git(
        &root,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            &branch_arg,
            &path_arg,
            "HEAD",
        ],
    )
    .await?;
    exclude_worktrees(&root).await;
    Ok(WorktreeInfo {
        path: format!("{WORKTREES_DIR}/{name}"),
        branch,
        base,
    })
}

/// Keep worktrees out of the parent workspace's `git status` without touching
/// tracked files. Uses the repository's info/exclude, which may live outside
/// the workspace when the workspace itself is a worktree.
async fn exclude_worktrees(root: &Path) {
    let Ok(output) = git(root, &["rev-parse", "--git-path", "info/exclude"]).await else {
        return;
    };
    let raw = stdout(&output);
    if raw.is_empty() {
        return;
    }
    let path = if Path::new(&raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        root.join(raw)
    };
    if let Some(parent) = path.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let existing = tokio::fs::read_to_string(&path).await.unwrap_or_default();
    if existing.lines().any(|line| line.trim() == ".worktrees/") {
        return;
    }
    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str(".worktrees/\n");
    let _ = tokio::fs::write(&path, updated).await;
}

pub async fn status(
    config: &ExecutorConfig,
    scope: &str,
    name: &str,
    base: Option<&str>,
) -> Result<WorktreeStatus> {
    validate_name(name)?;
    let root = config.workspace_for(scope);
    let path = worktree_path(&root, name);
    if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
        bail!("worktree does not exist");
    }
    let branch = stdout(&git(&path, &["rev-parse", "--abbrev-ref", "HEAD"]).await?);
    let commits = match base.filter(|value| !value.trim().is_empty()) {
        Some(base) => {
            let range = format!("{base}..HEAD");
            stdout(&git(&path, &["rev-list", "--count", &range]).await?)
                .parse::<i64>()
                .unwrap_or(0)
        }
        None => 0,
    };
    let dirty = !stdout(&git(&path, &["status", "--porcelain"]).await?).is_empty();
    Ok(WorktreeStatus {
        path: format!("{WORKTREES_DIR}/{name}"),
        branch,
        commits,
        dirty,
    })
}

/// Remove a worktree and its branch. Uncommitted work is discarded; callers
/// are expected to have surfaced the branch to the user first.
pub async fn remove(config: &ExecutorConfig, scope: &str, name: &str) -> Result<bool> {
    validate_name(name)?;
    let root = config.workspace_for(scope);
    let path = worktree_path(&root, name);
    // Stale checkpoints for a removed worktree are useless and can be large.
    let worktree_scope = format!("{scope}/.worktrees/{name}");
    let _ = super::snapshots::purge(config, &worktree_scope).await;
    if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return Ok(false);
    }
    git(
        &root,
        &["worktree", "remove", "--force", &path.to_string_lossy()],
    )
    .await?;
    let branch = format!("wency-subagent/{name}");
    let _ = git(&root, &["branch", "-D", &branch]).await;
    Ok(true)
}
