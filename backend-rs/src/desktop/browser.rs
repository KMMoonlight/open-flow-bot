use crate::executor::ExecutorConfig;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
};

pub async fn launch(config: &mut ExecutorConfig, root: &Path) -> Option<Child> {
    let executable = std::env::current_exe().ok()?;
    let script = executable.parent()?.join("../Resources/browser/server.js");
    let script = if cfg!(debug_assertions) && !script.is_file() {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../browser/server.js")
    } else {
        script
    };
    if !script.is_file()
        || !Path::new("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome").is_file()
    {
        return None;
    }
    let node = ["/usr/local/bin/node", "/opt/homebrew/bin/node"]
        .into_iter()
        .find(|p| Path::new(p).is_file())?;
    let home = root.join("browser");
    std::fs::create_dir_all(&home).ok()?;
    let mut child = Command::new(node)
        .arg(script)
        .env_clear()
        .current_dir(&home)
        .env("HOME", &home)
        .env("TMPDIR", &home)
        .env("PATH", "/usr/bin:/bin")
        .env("WENCY_DESKTOP_BROWSER", "1")
        .env("BROWSER_PROVIDER", "local")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut lines = BufReader::new(child.stdout.take()?).lines();
    let line = tokio::time::timeout(Duration::from_secs(8), lines.next_line())
        .await
        .ok()?
        .ok()??;
    let identity: serde_json::Value = serde_json::from_str(&line).ok()?;
    let port = u16::try_from(identity["port"].as_u64()?).ok()?;
    let token = identity["token"].as_str()?;
    if port == 0 || token.len() != 64 {
        return None;
    }
    config.browser_token = token.into();
    config.browser_url = Some(format!("http://127.0.0.1:{port}"));
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    Some(child)
}
