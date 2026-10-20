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
    raw: &str,
    allow_files: bool,
    must_exist: bool,
) -> Result<PathBuf, GuardError> {
    let raw = if raw.trim().is_empty() {
        "."
    } else {
        raw.trim()
    };
    let candidate = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        config.workspace_dir.join(raw)
    };

    let resolved = if candidate.exists() {
        std::fs::canonicalize(&candidate)?
    } else {
        if must_exist {
            return Err(GuardError::Missing);
        }
        let parent = candidate.parent().unwrap_or(&config.workspace_dir);
        std::fs::create_dir_all(parent)?;
        let parent = std::fs::canonicalize(parent)?;
        match candidate.file_name() {
            Some(name) => parent.join(name),
            None => parent,
        }
    };

    let workspace = config.workspace_dir.as_path();
    let in_workspace = resolved == workspace || resolved.starts_with(workspace);
    let in_files =
        allow_files && (resolved == config.files_dir || resolved.starts_with(&config.files_dir));
    if !in_workspace && !in_files {
        return Err(GuardError::Escape);
    }
    Ok(resolved)
}
