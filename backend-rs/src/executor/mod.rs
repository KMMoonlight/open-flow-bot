pub mod guard;
pub mod routes;
pub mod runner;

use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct ExecutorConfig {
    pub workspace_dir: PathBuf,
    pub files_dir: PathBuf,
    pub token: String,
    pub max_output_bytes: usize,
}

impl ExecutorConfig {
    pub fn from_env() -> anyhow::Result<Self> {
        let workspace_dir =
            PathBuf::from(std::env::var("WORKSPACE_DIR").unwrap_or_else(|_| "/workspace".into()));
        let files_dir =
            PathBuf::from(std::env::var("FILES_DIR").unwrap_or_else(|_| "/files".into()));
        std::fs::create_dir_all(&workspace_dir)?;
        std::fs::create_dir_all(&files_dir)?;
        Ok(Self {
            workspace_dir: std::fs::canonicalize(&workspace_dir).unwrap_or(workspace_dir),
            files_dir: std::fs::canonicalize(&files_dir).unwrap_or(files_dir),
            token: std::env::var("EXECUTOR_TOKEN").unwrap_or_else(|_| "dev-executor-token".into()),
            max_output_bytes: std::env::var("MAX_OUTPUT_BYTES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(200_000),
        })
    }
}

#[derive(Clone)]
pub struct ExecutorState {
    pub config: Arc<ExecutorConfig>,
}
