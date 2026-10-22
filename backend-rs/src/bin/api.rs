use std::net::SocketAddr;

use personal_agent_backend::config::Config;
use personal_agent_backend::config_center;
use personal_agent_backend::routes;
use personal_agent_backend::services::secrets::SecretStore;
use personal_agent_backend::state::build_state;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut config = Config::from_env()?;
    config.ensure_dirs()?;

    // Console-managed overrides are applied before the runtime is built so a
    // restart is enough to activate every setting, without editing .env.
    let pool = personal_agent_backend::db::connect(&config).await?;
    let secrets = SecretStore::new(
        pool.clone(),
        config.secrets_key.as_deref(),
        config.secrets_key_previous.as_deref(),
    );
    let overrides = config_center::load_overrides(&pool, &secrets)
        .await
        .map_err(anyhow::Error::msg)?;
    if !overrides.is_empty() {
        config = Config::build_with(config.data_dir.clone(), &overrides)?;
    }
    let state = build_state(config).await?;
    if state.config.scheduler_enabled {
        state.scheduler.start().await;
    }
    let mcp = state.mcp.clone();
    tokio::spawn(async move {
        let _ = mcp.refresh_all().await;
    });
    let app = routes::app(state.clone());

    let addr: SocketAddr = std::env::var("ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("api listening on {addr}");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    // In-flight turns are process-local tasks. Mark them interrupted so clients
    // do not see a permanently "running" turn after a clean shutdown.
    if let Err(error) = personal_agent_backend::agent::runtime::recover_turns(&state.db).await {
        tracing::warn!(%error, "failed to mark unfinished turns after shutdown");
    }
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
    tracing::info!("shutdown signal received");
}
