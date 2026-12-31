use super::ExecutorConfig;

pub const BIN: &str = "/usr/bin/sandbox-exec";

const PROFILE: &str = r#"
(version 1)
(deny default)
(import "dyld-support.sb")
(allow process-fork process-exec)
(allow signal (target self))
(allow sysctl-read)
(allow file-read* file-map-executable
  (subpath "/bin") (subpath "/usr/bin") (subpath "/usr/lib")
  (subpath "/usr/libexec") (subpath "/System")
  (subpath "/Library/Developer/CommandLineTools")
  (subpath "/Applications/Xcode.app/Contents/Developer")
  (literal "/private/etc/localtime") (literal "/dev/urandom")
  (literal "/dev/random") (literal "/dev/zero"))
(allow file-read-metadata (literal "/") (literal "/usr") (literal "/dev"))
(allow file-read* file-write* (literal "/dev/null"))
(allow file-read* file-write* file-map-executable (subpath (param "RUN_ROOT")) (subpath (param "USER_FILES")))
"#;
fn profile(network: bool) -> String {
    let mut rules = PROFILE.to_string();
    if network {
        rules.push_str("\n(allow network*)\n");
    }
    rules
}
pub fn probe() -> anyhow::Result<()> {
    anyhow::ensure!(
        cfg!(target_os = "macos"),
        "SANDBOX_MODE=seatbelt requires macOS"
    );
    let output = std::process::Command::new(BIN)
        .env_clear()
        .args([
            "-D",
            "RUN_ROOT=/var/empty",
            "-D",
            "USER_FILES=/var/empty",
            "-p",
            &profile(false),
            "/bin/bash",
            "--noprofile",
            "--norc",
            "-c",
            "true",
        ])
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "macOS sandbox probe failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

pub fn args(c: &ExecutorConfig, scope: &str, network: bool) -> Vec<String> {
    let mut rules = profile(network);
    if crate::desktop::grants::enabled() {
        rules.push_str("\n(deny file-write* (subpath (param \"USER_FILES\")))\n");
    }
    if !crate::desktop::grants::access(scope).unwrap_or(false) {
        rules.push_str("\n(deny file-write* (subpath (param \"RUN_ROOT\")))\n");
    }
    for ancestor in c.workspace_for(scope).ancestors().skip(1) {
        if let Ok(name) = serde_json::to_string(&ancestor.to_string_lossy()) {
            rules.push_str(&format!("\n(allow file-read-metadata (literal {name}))"));
        }
    }
    vec![
        "-D".into(),
        format!("RUN_ROOT={}", c.workspace_for(scope).display()),
        "-D".into(),
        format!("USER_FILES={}", c.files_for(scope).display()),
        "-p".into(),
        rules,
    ]
}

pub fn env(
    cmd: &mut tokio::process::Command,
    c: &ExecutorConfig,
    scope: &str,
    extra: &[(String, String)],
) {
    let base = c.workspace_for(scope);
    cmd.env(
        "PATH",
        "/Library/Developer/CommandLineTools/usr/bin:/usr/bin:/bin",
    )
    .env("LC_ALL", "C")
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .env("GIT_CONFIG_GLOBAL", "/dev/null")
    .env("GIT_ATTR_NOSYSTEM", "1")
    .env("TMPDIR", &base)
    .env("HOME", &base)
    .env("WENCY_WORKSPACE", &base)
    .env("WENCY_FILES", c.files_for(scope));
    for (k, v) in extra {
        cmd.env(k, v);
    }
}

pub fn cli(args: &mut [String]) -> Result<(), String> {
    let Some(raw) = std::env::var_os("DEV_CLI_BINARY").filter(|v| !v.is_empty()) else {
        return Ok(());
    };
    let bin = std::path::PathBuf::from(raw)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !bin.is_file() || !bin.starts_with("/Applications") {
        return Err("expected installed CLI under /Applications".into());
    }
    let index = args
        .iter()
        .position(|s| s == "-p")
        .ok_or("sandbox profile missing")?;
    let name = serde_json::to_string(&bin.to_string_lossy()).map_err(|e| e.to_string())?;
    args[index + 1].push_str(&format!(
        "\n(allow file-read* file-map-executable (literal {name}))"
    ));
    Ok(())
}
