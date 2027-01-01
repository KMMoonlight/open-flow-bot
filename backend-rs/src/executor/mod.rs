pub mod browser;
pub mod guard;
mod limits;
pub mod mcp_stdio;
pub mod processes;
pub mod routes;
pub mod runner;
pub mod search;
mod seatbelt;
pub mod snapshots;
pub mod workbench;
pub mod worktrees;

use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxMode {
    None,
    Seatbelt,
}

impl SandboxMode {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Seatbelt => "seatbelt",
            Self::None => "none",
        }
    }
}

pub struct ExecutorConfig {
    pub workspace_dir: PathBuf,
    pub files_dir: PathBuf,
    pub token: String,
    pub max_output_bytes: usize,
    pub browser_url: Option<String>,
    pub browser_token: String,
    pub browser_timeout_seconds: u64,
    pub snapshots_enabled: bool,
    pub snapshots_dir: PathBuf,
    pub snapshots_max_count: usize,
    pub snapshots_max_total_mb: u64,
    pub snapshots_max_file_mb: u64,
    pub snapshots_shell_always: bool,
    pub egress_proxy_url: Option<String>,
    pub sandbox_mode: SandboxMode,
    pub sandbox_network: bool,
}

impl ExecutorConfig {
    pub fn workspace_for(&self, scope: &str) -> PathBuf {
        self.workspace_dir.join(safe_scope(scope))
    }

    pub fn files_for(&self, scope: &str) -> PathBuf {
        self.files_dir.join(files_scope(scope))
    }

    pub fn snapshots_for(&self, scope: &str) -> PathBuf {
        self.snapshots_dir.join(safe_scope(scope))
    }

    pub fn from_env() -> anyhow::Result<Self> {
        seatbelt::probe()?;
        Self::from_directories(SandboxMode::Seatbelt)
    }

    pub fn for_fixture() -> anyhow::Result<Self> {
        anyhow::ensure!(std::env::var("WENCY_TEST_FIXTURE").as_deref() == Ok("1"));
        Self::from_directories(SandboxMode::None)
    }

    fn from_directories(sandbox_mode: SandboxMode) -> anyhow::Result<Self> {
        let workspace_dir = PathBuf::from(std::env::var("WORKSPACE_DIR")?);
        let files_dir = PathBuf::from(std::env::var("FILES_DIR")?);
        let snapshots_dir = PathBuf::from(std::env::var("SNAPSHOTS_DIR")?);
        std::fs::create_dir_all(&workspace_dir)?;
        std::fs::create_dir_all(&files_dir)?;
        std::fs::create_dir_all(&snapshots_dir)?;
        let workspace_dir = workspace_dir.canonicalize()?;
        let files_dir = files_dir.canonicalize()?;
        let snapshots_dir = snapshots_dir.canonicalize()?;
        limits::Policy::validate()?;
        if sandbox_mode != SandboxMode::None {
            runner::validate_data_roots([&workspace_dir, &files_dir, &snapshots_dir])?;
        }
        Ok(Self {
            workspace_dir,
            files_dir,
            token: uuid::Uuid::new_v4().to_string(),
            max_output_bytes: std::env::var("MAX_OUTPUT_BYTES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(200_000),
            browser_url: None,
            browser_token: String::new(),
            browser_timeout_seconds: std::env::var("BROWSER_TIMEOUT_SECONDS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(90),
            snapshots_enabled: env_bool_default("SNAPSHOTS_ENABLED", true),
            snapshots_dir,
            snapshots_max_count: std::env::var("SNAPSHOTS_MAX_COUNT")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(50)
                .min(1_000),
            snapshots_max_total_mb: std::env::var("SNAPSHOTS_MAX_TOTAL_MB")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(500)
                .min(100_000),
            snapshots_max_file_mb: std::env::var("SNAPSHOTS_MAX_FILE_MB")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(10)
                .min(10_000),
            snapshots_shell_always: env_bool_default("SNAPSHOTS_SHELL_ALWAYS", true),
            egress_proxy_url: std::env::var("EGRESS_PROXY_URL")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            sandbox_mode,
            sandbox_network: env_bool_default(
                "SANDBOX_NETWORK",
                sandbox_mode != SandboxMode::Seatbelt,
            ),
        })
    }
}

#[derive(Clone)]
pub struct ExecutorState {
    pub config: Arc<ExecutorConfig>,
    pub processes: Arc<processes::ProcessRegistry>,
}

fn env_bool_default(key: &str, default: bool) -> bool {
    match std::env::var(key) {
        Ok(value) => matches!(
            value.to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => default,
    }
}

fn scope_components(value: &str) -> Vec<String> {
    let mut components = Vec::new();
    for part in value.split('/') {
        let cleaned: String = part
            .chars()
            .filter(|value| {
                value.is_ascii_alphanumeric() || *value == '_' || *value == '-' || *value == '.'
            })
            .collect();
        if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
            continue;
        }
        components.push(cleaned);
        if components.len() >= 4 {
            break;
        }
    }
    if components.is_empty() {
        components.push("default".into());
    }
    components
}

fn safe_scope(value: &str) -> String {
    scope_components(value).join("/")
}

fn files_scope(value: &str) -> String {
    crate::desktop::grants::file_owner(value)
        .map(str::to_owned)
        .unwrap_or_else(|| scope_root(value))
}

fn scope_root(value: &str) -> String {
    scope_components(value).remove(0)
}

#[cfg(test)]
mod tests {

    #[test]
    fn sandbox_rejects_overlapping_and_shared_data_roots() {
        use super::runner::validate_data_roots;
        use std::path::Path;
        let files = Path::new("/files");
        let snapshots = Path::new("/snapshots");
        for path in ["/usr/share/private", "/files/subfolder", "/snapshots", "/"] {
            assert!(validate_data_roots([Path::new(path), files, snapshots]).is_err());
        }
        validate_data_roots([Path::new("/workspace"), files, snapshots]).unwrap();
    }
}
