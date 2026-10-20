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
        match candidate.file_name() {
            Some(name) => parent.join(name),
            None => parent,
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
