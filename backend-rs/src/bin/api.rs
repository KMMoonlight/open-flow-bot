use std::net::SocketAddr;

use personal_agent_backend::config::Config;
use personal_agent_backend::config_center;
use personal_agent_backend::routes;
use personal_agent_backend::services::secrets::SecretStore;
use personal_agent_backend::state::build_gateway;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::from_filename(".env.gateway").ok();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let mut config = Config::gateway_env()?;

    let addr: SocketAddr = std::env::var("ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let owner = std::fs::File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(config.data_dir.join("api.lock"))?;
    owner
        .try_lock()
        .map_err(|_| anyhow::anyhow!("该数据目录已有 API 实例运行"))?;
    let pool = personal_agent_backend::db::connect(&config).await?;
    let secrets = SecretStore::new(
        pool.clone(),
        config.secrets_key.as_deref(),
        config.secrets_key_previous.as_deref(),
    );
    let mut overrides = config_center::load_overrides(&pool, &secrets)
        .await
        .map_err(anyhow::Error::msg)?;
    overrides.retain(|key, _| config_center::gateway_key(key));
    if !overrides.is_empty() {
        config = Config::build_with(config.data_dir.clone(), &overrides)?;
    }
    let state = build_gateway(config).await?;
    routes::inference::recover(&state.db).await?;
    let app = routes::app(state.clone());

    tracing::info!("api listening on {addr}");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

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
