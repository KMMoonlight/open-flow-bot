use std::net::SocketAddr;

use personal_agent_backend::config::Config;
use personal_agent_backend::routes;
use personal_agent_backend::state::build_state;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let config = Config::from_env()?;
    config.ensure_dirs()?;
    let state = build_state(config).await?;
    if state.config.scheduler_enabled {
        state.scheduler.start().await;
    }
    let mcp = state.mcp.clone();
    tokio::spawn(async move {
        let _ = mcp.refresh().await;
    });
    let app = routes::app(state);

    let addr: SocketAddr = std::env::var("ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("api listening on {addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
