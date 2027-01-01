use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use tokio::process::Command;

use super::{ExecutorConfig, SandboxMode, guard};

pub const WORKTREES_DIR: &str = ".worktrees";

#[derive(Clone, Debug, Serialize)]
pub struct WorktreeInfo {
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

pub(super) async fn git(
    config: &ExecutorConfig,
    scope: &str,
    root: &Path,
    args: &[&str],
) -> Result<std::process::Output> {
    let workspace = guard::scoped_root(&config.workspace_dir, scope)?;
    let relative = root.strip_prefix(&workspace)?;
    let mut command = if config.sandbox_mode == SandboxMode::None {
        let mut git = Command::new("git");
        git.current_dir(root);
        git
    } else if config.sandbox_mode == SandboxMode::Seatbelt {
        let mut git = Command::new(super::seatbelt::BIN);
        git.current_dir(root)
            .args(super::seatbelt::args(config, scope, false))
            .arg("/Library/Developer/CommandLineTools/usr/bin/git");
        git
    } else {
        let mut bwrap = Command::new(&config.bwrap_bin);
        bwrap
            .args(super::runner::sandbox_base(config.sandbox_mode))
            .arg("--bind")
            .arg(&workspace)
            .arg("/workspace")
            .arg("--chdir")
            .arg(Path::new("/workspace").join(relative))
            .args([
                "--setenv",
                "GIT_CONFIG_NOSYSTEM",
                "1",
                "--setenv",
                "GIT_CONFIG_GLOBAL",
                "/dev/null",
                "--setenv",
                "GIT_ATTR_NOSYSTEM",
                "1",
                "--",
                "/usr/bin/git",
            ]);
        bwrap
    };
    super::runner::local_child_env(&mut command);
    if config.sandbox_mode == SandboxMode::Seatbelt {
        super::seatbelt::env(&mut command, config, scope, &[]);
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdin(std::process::Stdio::null())
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.quotePath=false",
            "-c",
            "gc.auto=0",
            "-c",
            "credential.helper=",
            "-c",
            "user.name=open flow bot",
            "-c",
            "user.email=workspace@localhost",
        ])
        .args(args);
    let (mut child, _lease) = super::limits::spawn(config, scope, &mut command).await?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let read = async {
        let (a, b, status) = tokio::join!(
            super::runner::read_capped(stdout, 4 * 1024 * 1024),
            super::runner::read_capped(stderr, 32 * 1024),
            child.wait()
        );
        anyhow::ensure!(!a.1, "git output too large");
        Ok::<_, anyhow::Error>(std::process::Output {
            stdout: a.0,
            stderr: b.0,
            status: status.context("run git")?,
        })
    };
    let output = tokio::time::timeout(std::time::Duration::from_secs(30), read).await??;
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

pub async fn create(config: &ExecutorConfig, scope: &str, name: &str) -> Result<WorktreeInfo> {
    validate_name(name)?;
    let root = guard::scoped_root(&config.workspace_dir, scope)?;
    tokio::fs::create_dir_all(&root)
        .await
        .with_context(|| format!("create workspace {}", root.display()))?;
    git(
        config,
        scope,
        &root,
        &["rev-parse", "--is-inside-work-tree"],
    )
    .await?;
    let base = stdout(&git(config, scope, &root, &["rev-parse", "HEAD"]).await?);
    if base.is_empty() {
        bail!("workspace repository has no commits");
    }
    let path = worktree_path(&root, name);
    if tokio::fs::try_exists(&path).await.unwrap_or(false) {
        bail!("worktree already exists");
    }
    let branch = format!("wency-subagent/{name}");
    let branch_arg = branch.clone();
    let path_arg = format!("{WORKTREES_DIR}/{name}");
    git(
        config,
        scope,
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
    exclude_worktrees(config, scope, &root).await;
    Ok(WorktreeInfo {
        path: format!("{WORKTREES_DIR}/{name}"),
        branch,
        base,
    })
}

async fn exclude_worktrees(config: &ExecutorConfig, scope: &str, root: &Path) {
    let Ok(output) = git(
        config,
        scope,
        root,
        &["rev-parse", "--git-path", "info/exclude"],
    )
    .await
    else {
        return;
    };
    let raw = stdout(&output);
    if raw.is_empty() {
        return;
    }
    let Ok(path) = guard::resolve_path(config, scope, &raw, false, false) else {
        return;
    };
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
    let root = guard::scoped_root(&config.workspace_dir, scope)?;
    let path = worktree_path(&root, name);
    if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
        bail!("worktree does not exist");
    }
    let branch = stdout(&git(config, scope, &path, &["rev-parse", "--abbrev-ref", "HEAD"]).await?);
    let commits = match base.filter(|value| !value.trim().is_empty()) {
        Some(base) => {
            let range = format!("{base}..HEAD");
            stdout(&git(config, scope, &path, &["rev-list", "--count", &range]).await?)
                .parse::<i64>()
                .unwrap_or(0)
        }
        None => 0,
    };
    let dirty = !stdout(&git(config, scope, &path, &["status", "--porcelain"]).await?).is_empty();
    Ok(WorktreeStatus {
        path: format!("{WORKTREES_DIR}/{name}"),
        branch,
        commits,
        dirty,
    })
}

pub async fn remove(config: &ExecutorConfig, scope: &str, name: &str) -> Result<bool> {
    validate_name(name)?;
    let root = guard::scoped_root(&config.workspace_dir, scope)?;
    let path = worktree_path(&root, name);
    let worktree_scope = format!("{scope}/.worktrees/{name}");
    let _ = super::snapshots::purge(config, &worktree_scope).await;
    if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return Ok(false);
    }
    git(
        config,
        scope,
        &root,
        &[
            "worktree",
            "remove",
            "--force",
            &format!("{WORKTREES_DIR}/{name}"),
        ],
    )
    .await?;
    let branch = format!("wency-subagent/{name}");
    let _ = git(config, scope, &root, &["branch", "-D", &branch]).await;
    Ok(true)
}
