use std::net::SocketAddr;
use std::sync::Arc;

use personal_agent_backend::executor::{ExecutorConfig, ExecutorState, routes};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    anyhow::ensure!(std::env::var("WENCY_TEST_FIXTURE").as_deref() == Ok("1"));
    let cwd = std::env::current_dir()?.canonicalize()?;
    let temp = std::env::temp_dir().canonicalize()?;
    anyhow::ensure!(cwd != temp && cwd.starts_with(temp));
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut config = match std::env::var("SANDBOX_MODE").as_deref() {
        Ok("none") => ExecutorConfig::for_fixture()?,
        Ok("seatbelt") => ExecutorConfig::from_env()?,
        _ => anyhow::bail!("Missing fixture sandbox selection"),
    };
    for dir in [
        &config.workspace_dir,
        &config.files_dir,
        &config.snapshots_dir,
    ] {
        anyhow::ensure!(dir.starts_with(&cwd));
    }
    let state_token = std::env::var("EXECUTOR_TOKEN")?;
    config.token = state_token.clone();
    if let Ok(url) = std::env::var("BROWSER_URL") {
        let endpoint = reqwest::Url::parse(&url)?;
        anyhow::ensure!(endpoint.scheme() == "http" && endpoint.host_str() == Some("127.0.0.1"));
        config.browser_url = Some(url);
        config.browser_token = std::env::var("BROWSER_TOKEN")?;
    }
    let state = ExecutorState {
        config: Arc::new(config),
        processes: Arc::new(Default::default()),
    };
    let app = routes::app(state);

    let addr: SocketAddr = std::env::var("ADDR")?.parse()?;
    anyhow::ensure!(addr.ip().is_loopback());
    anyhow::ensure!(!state_token.is_empty());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("executor listening on {addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
