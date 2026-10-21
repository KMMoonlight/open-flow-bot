pub mod browser;
pub mod guard;
pub mod mcp_stdio;
pub mod processes;
pub mod routes;
pub mod runner;
pub mod search;
pub mod snapshots;
pub mod worktrees;

use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxMode {
    None,
    Auto,
    Bwrap,
}

impl SandboxMode {
    fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "bwrap" | "bubblewrap" => Self::Bwrap,
            "none" | "off" | "0" => Self::None,
            _ => Self::Auto,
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
    /// Retain at most this many checkpoints per scope; 0 disables the cap.
    pub snapshots_max_count: usize,
    /// Soft cap for the shadow store, in megabytes; 0 disables the cap.
    pub snapshots_max_total_mb: u64,
    /// Skip individual files larger than this, in megabytes; 0 tracks all.
    pub snapshots_max_file_mb: u64,
    /// Snapshot before every shell/process start instead of only commands
    /// that look destructive. Defaults to true so unnoticed writes are still
    /// recoverable.
    pub snapshots_shell_always: bool,
    pub egress_proxy_url: Option<String>,
    pub sandbox_mode: SandboxMode,
    pub sandbox_network: bool,
    pub bwrap_bin: String,
}

impl ExecutorConfig {
    pub fn workspace_for(&self, scope: &str) -> PathBuf {
        self.workspace_dir.join(safe_scope(scope))
    }

    /// Uploads belong to the user, not to a subagent worktree, so only the
    /// first scope component is used here.
    pub fn files_for(&self, scope: &str) -> PathBuf {
        self.files_dir.join(scope_root(scope))
    }

    pub fn snapshots_for(&self, scope: &str) -> PathBuf {
        self.snapshots_dir.join(safe_scope(scope))
    }

    pub fn from_env() -> anyhow::Result<Self> {
        let workspace_dir =
            PathBuf::from(std::env::var("WORKSPACE_DIR").unwrap_or_else(|_| "/workspace".into()));
        let files_dir =
            PathBuf::from(std::env::var("FILES_DIR").unwrap_or_else(|_| "/files".into()));
        let snapshots_dir =
            PathBuf::from(std::env::var("SNAPSHOTS_DIR").unwrap_or_else(|_| "/snapshots".into()));
        std::fs::create_dir_all(&workspace_dir)?;
        std::fs::create_dir_all(&files_dir)?;
        std::fs::create_dir_all(&snapshots_dir)?;
        let bwrap_bin = std::env::var("BWRAP_BIN").unwrap_or_else(|_| "bwrap".into());
        let requested_sandbox =
            SandboxMode::parse(&std::env::var("SANDBOX_MODE").unwrap_or_else(|_| "auto".into()));
        let sandbox_mode = match requested_sandbox {
            SandboxMode::Auto => {
                if bwrap_works(&bwrap_bin) {
                    SandboxMode::Bwrap
                } else {
                    tracing::warn!("bubblewrap not available; executor sandbox disabled");
                    SandboxMode::None
                }
            }
            mode => mode,
        };
        Ok(Self {
            workspace_dir: std::fs::canonicalize(&workspace_dir).unwrap_or(workspace_dir),
            files_dir: std::fs::canonicalize(&files_dir).unwrap_or(files_dir),
            token: std::env::var("EXECUTOR_TOKEN").unwrap_or_else(|_| "dev-executor-token".into()),
            max_output_bytes: std::env::var("MAX_OUTPUT_BYTES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(200_000),
            browser_url: std::env::var("BROWSER_URL")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            browser_token: std::env::var("BROWSER_TOKEN").unwrap_or_default(),
            browser_timeout_seconds: std::env::var("BROWSER_TIMEOUT_SECONDS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(90),
            snapshots_enabled: env_bool_default("SNAPSHOTS_ENABLED", true),
            snapshots_dir: std::fs::canonicalize(&snapshots_dir).unwrap_or(snapshots_dir),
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
            sandbox_network: env_bool_default("SANDBOX_NETWORK", true),
            bwrap_bin,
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

/// A scope is a `/`-separated relative path below the executor roots. The
/// first component is the user; a subagent worktree appends
/// `.worktrees/<name>`, so its workspace and snapshots resolve inside that
/// worktree while uploads stay at the user level. Each component is reduced to
/// a safe character set, `.`/`..` are dropped, and nesting is capped.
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

fn scope_root(value: &str) -> String {
    scope_components(value).remove(0)
}

fn bwrap_works(bin: &str) -> bool {
    std::process::Command::new(bin)
        .args(["--unshare-all", "--ro-bind", "/", "/", "--", "true"])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}
