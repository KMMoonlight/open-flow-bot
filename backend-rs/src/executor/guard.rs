use std::path::{Path, PathBuf};

use thiserror::Error;

use super::ExecutorConfig;

#[derive(Debug, Error)]
pub enum GuardError {
    #[error("path escapes /workspace and /files")]
    Escape,
    #[error("path does not exist")]
    Missing,
    #[error("not a directory")]
    NotDirectory,
    #[error("not a file")]
    NotFile,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

fn ensure_directory(
    root: &Path,
    relative: &Path,
    allow_links: bool,
) -> Result<PathBuf, GuardError> {
    let mut current = root.to_path_buf();
    for part in relative.components() {
        use std::path::Component;
        match part {
            Component::Normal(name) => current.push(name),
            Component::CurDir => continue,
            _ => return Err(GuardError::Escape),
        }
        match std::fs::create_dir(&current) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if !allow_links && current.symlink_metadata()?.is_symlink() {
                    return Err(GuardError::Escape);
                }
                current = current.canonicalize()?;
                if !current.starts_with(root) {
                    return Err(GuardError::Escape);
                }
                if !current.is_dir() {
                    return Err(GuardError::NotDirectory);
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(current)
}

pub(super) fn scoped_root(base: &Path, scope: &str) -> Result<PathBuf, GuardError> {
    if super::safe_scope(scope) != scope {
        return Err(GuardError::Escape);
    }
    std::fs::create_dir_all(base)?;
    ensure_directory(&base.canonicalize()?, Path::new(scope), false)
}

pub fn resolve_path(
    config: &ExecutorConfig,
    scope: &str,
    raw: &str,
    allow_files: bool,
    must_exist: bool,
) -> Result<PathBuf, GuardError> {
    let raw = if raw.trim().is_empty() {
        "."
    } else {
        raw.trim()
    };
    let workspace_root = scoped_root(&config.workspace_dir, scope)?;
    let files_root = scoped_root(&config.files_dir, &super::scope_root(scope))?;
    let candidate = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        workspace_root.join(raw)
    };

    let resolved = if candidate.exists() {
        std::fs::canonicalize(&candidate)?
    } else {
        if must_exist {
            return Err(GuardError::Missing);
        }
        let parent = candidate.parent().unwrap_or(&workspace_root);
        let parent = if let Ok(relative) = parent.strip_prefix(&workspace_root) {
            ensure_directory(&workspace_root, relative, true)?
        } else if allow_files && parent.starts_with(&files_root) {
            ensure_directory(
                &files_root,
                parent
                    .strip_prefix(&files_root)
                    .map_err(|_| GuardError::Escape)?,
                true,
            )?
        } else {
            return Err(GuardError::Escape);
        };
        let target = match candidate.file_name() {
            Some(name) => parent.join(name),
            None => parent,
        };
        match std::fs::symlink_metadata(&target) {
            Ok(metadata) if metadata.file_type().is_symlink() => return Err(GuardError::Escape),
            Ok(_) => std::fs::canonicalize(&target)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => target,
            Err(error) => return Err(error.into()),
        }
    };

    let workspace = workspace_root.as_path();
    let in_workspace = resolved == workspace || resolved.starts_with(workspace);
    let in_files = allow_files && (resolved == files_root || resolved.starts_with(&files_root));
    if !in_workspace && !in_files {
        return Err(GuardError::Escape);
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor::SandboxMode;

    fn test_config(root: &Path) -> ExecutorConfig {
        ExecutorConfig {
            workspace_dir: root.join("workspace"),
            files_dir: root.join("files"),
            token: "test".into(),
            max_output_bytes: 64 * 1024,
            browser_url: None,
            browser_token: String::new(),
            browser_timeout_seconds: 30,
            snapshots_enabled: false,
            snapshots_dir: root.join("snapshots"),
            snapshots_max_count: 50,
            snapshots_max_total_mb: 500,
            snapshots_max_file_mb: 10,
            snapshots_shell_always: true,
            egress_proxy_url: None,
            sandbox_mode: SandboxMode::None,
            sandbox_network: true,
            bwrap_bin: "bwrap".into(),
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_dangling_symlink_leaf() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = test_config(dir.path());
        let workspace = config.workspace_for("user");
        std::fs::create_dir_all(&workspace).unwrap();
        std::os::unix::fs::symlink(dir.path().join("outside.txt"), workspace.join("escape"))
            .unwrap();

        let error = resolve_path(&config, "user", "escape", false, false).unwrap_err();
        assert!(matches!(error, GuardError::Escape));
    }

    #[test]
    fn allows_new_files_under_the_workspace() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = test_config(dir.path());
        let resolved = resolve_path(&config, "user", "sub/new.txt", false, false).unwrap();
        assert!(resolved.ends_with("sub/new.txt"));
    }

    #[cfg(unix)]
    #[test]
    fn scoped_roots_and_parent_creation_stay_inside_the_user_directory() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = test_config(dir.path());
        let alice = resolve_path(&config, "alice", ".", false, true).unwrap();
        let bob = resolve_path(&config, "bob", ".", false, true).unwrap();
        std::os::unix::fs::symlink(&bob, alice.join(".worktrees")).unwrap();
        for (scope, path) in [
            ("alice", "../bob/new/a"),
            ("alice", ".worktrees/new/a"),
            ("alice/.worktrees/new", "."),
            ("../bob", "new/a"),
        ] {
            assert!(matches!(
                resolve_path(&config, scope, path, false, false),
                Err(GuardError::Escape)
            ));
        }
        assert!(!bob.join("new").exists());
    }
}
