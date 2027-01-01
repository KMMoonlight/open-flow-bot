#[path = "../tests/support/sandbox.rs"]
mod sandbox;
use std::net::SocketAddr;

use personal_agent_backend::config::Config;
use personal_agent_backend::config_center;
use personal_agent_backend::routes;
use personal_agent_backend::services::secrets::SecretStore;
use personal_agent_backend::state::build_state;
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

    let data = std::path::PathBuf::from(std::env::var("DATA_DIR")?);
    anyhow::ensure!(
        data.parent()
            .is_some_and(|dir| dir.canonicalize().ok() == Some(cwd.clone()))
    );
    let mut config = Config::from_env()?;
    config.ensure_dirs()?;

    let addr: SocketAddr = std::env::var("ADDR")?.parse()?;
    anyhow::ensure!(addr.ip().is_loopback());
    anyhow::ensure!(config.data_dir.starts_with(std::env::current_dir()?));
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
    let overrides = config_center::load_overrides(&pool, &secrets)
        .await
        .map_err(anyhow::Error::msg)?;
    if !overrides.is_empty() {
        config = Config::build_with(config.data_dir.clone(), &overrides)?;
    }
    config.sandbox = Some(sandbox::fixture(
        std::env::var("TEST_SANDBOX_URL")?,
        std::env::var("EXECUTOR_TOKEN").unwrap_or_default(),
    ));
    let state = build_state(config).await?;
    {
        state.memories.start_sync();
        tokio::spawn(routes::workbench::watch(state.clone()));
        tokio::spawn(
            personal_agent_backend::services::users::retry_execution_sync(
                state.db.clone(),
                state.executor.clone(),
            ),
        );
        if state.config.scheduler_enabled {
            state.scheduler.start().await;
        }
        let mcp = state.mcp.clone();
        tokio::spawn(async move {
            let _ = mcp.refresh_all().await;
        });
    }
    let app = routes::workspace(state.clone());

    let dispatcher = {
        tokio::spawn(
            personal_agent_backend::services::conversation_queue::dispatcher::run(state.clone()),
        )
    };
    tracing::info!("api listening on {addr}");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    {
        dispatcher.abort();
        let _ = dispatcher.await;
        if let Err(error) = personal_agent_backend::agent::runtime::recover_turns(&state.db).await {
            tracing::warn!(%error, "failed to mark unfinished turns after shutdown");
        }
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
