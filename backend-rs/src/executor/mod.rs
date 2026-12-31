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
    Auto,
    Bwrap,
    BwrapEmptyProc,
    Seatbelt,
}

impl SandboxMode {
    fn parse(value: &str) -> anyhow::Result<Self> {
        Ok(match value.trim().to_ascii_lowercase().as_str() {
            "bwrap" | "bubblewrap" => Self::Bwrap,
            "seatbelt" => Self::Seatbelt,
            "none" | "off" | "0" => Self::None,
            "auto" => Self::Auto,
            _ => anyhow::bail!("invalid SANDBOX_MODE: expected bwrap, seatbelt, auto or none"),
        })
    }

    fn resolve(self, bin: &str) -> anyhow::Result<Self> {
        if self == Self::None {
            tracing::warn!("local command sandbox explicitly disabled");
            return Ok(self);
        }
        if self == Self::Seatbelt {
            seatbelt::probe()?;
            return Ok(self);
        }
        let probe = |mode| {
            let check = if mode == Self::BwrapEmptyProc {
                "test -d /proc && test ! -e /proc/self && test ! -e /proc/1"
            } else {
                "test -r /proc/self/status"
            };
            std::process::Command::new(bin)
                .env_clear()
                .args(runner::sandbox_base(mode))
                .args(["--", "/bin/bash", "-c", check])
                .output()
        };
        let first = probe(Self::Bwrap)
            .map_err(|error| anyhow::anyhow!("Failed to start Bubblewrap ({bin}): {error}"))?;
        if first.status.success() {
            return Ok(Self::Bwrap);
        }
        let empty = probe(Self::BwrapEmptyProc)?;
        anyhow::ensure!(
            empty.status.success(),
            "bubblewrap probe failed ({bin}). Check BWRAP_BIN and Linux user namespaces. Isolated procfs: {}. Empty /proc: {}",
            String::from_utf8_lossy(&first.stderr).trim(),
            String::from_utf8_lossy(&empty.stderr).trim(),
        );
        tracing::info!("bubblewrap started with an empty /proc directory");
        Ok(Self::BwrapEmptyProc)
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Bwrap | Self::BwrapEmptyProc | Self::Auto => "bwrap",
            Self::Seatbelt => "seatbelt",
            Self::None => "none",
        }
    }

    pub(super) fn procfs(self) -> Option<&'static str> {
        match self {
            Self::Bwrap => Some("isolated"),
            Self::BwrapEmptyProc => Some("empty"),
            _ => None,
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
    pub bwrap_bin: String,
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
        let sandbox_mode =
            SandboxMode::parse(&std::env::var("SANDBOX_MODE").unwrap_or_else(|_| "bwrap".into()))?
                .resolve(&bwrap_bin)?;
        let workspace_dir = workspace_dir.canonicalize()?;
        let files_dir = files_dir.canonicalize()?;
        let snapshots_dir = snapshots_dir.canonicalize()?;
        let bwrap_bin = if sandbox_mode == SandboxMode::Seatbelt {
            seatbelt::BIN.into()
        } else {
            bwrap_bin
        };
        limits::Policy::validate()?;
        if sandbox_mode != SandboxMode::None {
            runner::validate_data_roots([&workspace_dir, &files_dir, &snapshots_dir])?;
        }
        Ok(Self {
            workspace_dir,
            files_dir,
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
    use super::SandboxMode;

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

    #[test]
    fn restricted_proc_keeps_every_other_bubblewrap_boundary() {
        let mut full = super::runner::sandbox_base(SandboxMode::Bwrap);
        let empty = super::runner::sandbox_base(SandboxMode::BwrapEmptyProc);
        let procfs = full
            .windows(2)
            .position(|w| w == ["--proc", "/proc"])
            .unwrap();
        full[procfs] = "--dir".into();
        assert_eq!(full, empty);
        assert_eq!(empty.iter().filter(|v| *v == "/proc").count(), 1);
        for flag in [
            "--unshare-all",
            "--clearenv",
            "--new-session",
            "--die-with-parent",
        ] {
            assert!(empty.iter().any(|v| v == flag));
        }
        assert_eq!(SandboxMode::BwrapEmptyProc.label(), "bwrap");
        assert_eq!(SandboxMode::BwrapEmptyProc.procfs(), Some("empty"));
    }

    #[test]
    fn sandbox_never_falls_back_to_host_execution() {
        let missing = "/nonexistent/wency-bwrap";
        for mode in ["auto", "bwrap"] {
            assert!(SandboxMode::parse(mode).unwrap().resolve(missing).is_err());
        }
        assert!(SandboxMode::parse("bwrrap").is_err());
        assert_eq!(
            SandboxMode::parse("none")
                .unwrap()
                .resolve(missing)
                .unwrap(),
            SandboxMode::None
        );
    }
}
