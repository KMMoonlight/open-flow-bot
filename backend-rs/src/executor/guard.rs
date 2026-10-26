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
    let workspace_root = config.workspace_for(scope);
    let files_root = config.files_for(scope);
    std::fs::create_dir_all(&workspace_root)?;
    std::fs::create_dir_all(&files_root)?;
    // Canonicalize the roots as well: the temp directory on macOS is reached
    // through `/var` -> `/private/var`, and comparing a canonical child with a
    // non-canonical root would reject every valid path.
    let workspace_root = std::fs::canonicalize(&workspace_root)?;
    let files_root = std::fs::canonicalize(&files_root)?;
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
        std::fs::create_dir_all(parent)?;
        let parent = std::fs::canonicalize(parent)?;
        let target = match candidate.file_name() {
            Some(name) => parent.join(name),
            None => parent,
        };
        // `exists()` follows symlinks, so a dangling link looks like a missing
        // file. Refuse the leaf when it is a symlink instead of adding the raw
        // name back to the path: the later open would follow it outside the
        // workspace. A regular file that appeared between the two checks is
        // canonicalized normally.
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
}
