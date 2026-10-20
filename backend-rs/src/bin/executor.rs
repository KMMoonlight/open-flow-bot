use std::net::SocketAddr;
use std::sync::Arc;

use personal_agent_backend::executor::{ExecutorConfig, ExecutorState, routes};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let config = ExecutorConfig::from_env()?;
    let state = ExecutorState {
        config: Arc::new(config),
        processes: Arc::new(Default::default()),
    };
    let app = routes::app(state);

    let addr: SocketAddr = std::env::var("ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8090".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("executor listening on {addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
