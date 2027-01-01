use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use anyhow::Result;
use sqlx::SqlitePool;

use crate::agent::executor_client::ExecutorClient;
use crate::agent::providers::ProviderRouter;
use crate::agent::runtime::AgentRuntime;
use crate::agent::tools::{ToolContext, ToolRegistry};
use crate::config::Config;
use crate::db;
use crate::events::EventBus;
use crate::services::mcp::McpHub;
use crate::services::memories::MemoryService;
use crate::services::memory::MemoryStore;
use crate::services::otel::OtelExporter;
use crate::services::provider_oauth;
use crate::services::rate_limit::RateLimiter;
use crate::services::scheduler::Scheduler;
use crate::services::secrets::SecretStore;
use crate::services::skills::SkillStore;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: SqlitePool,
    pub bus: EventBus,
    pub runtime: Arc<AgentRuntime>,
    pub scheduler: Arc<Scheduler>,
    pub executor: ExecutorClient,
    pub(crate) browser_control: Arc<crate::services::handoff::LiveControl>,
    pub mcp: McpHub,
    pub rate_limiter: Arc<RateLimiter>,
    pub secrets: SecretStore,
    pub otel: OtelExporter,
    pub memories: MemoryService,
    pub config_restart_pending: Arc<AtomicBool>,
    pub config_save_lock: Arc<tokio::sync::Mutex<()>>,
    pub version: &'static str,
    pub started_at: Instant,
}

pub async fn build_state(config: Config) -> Result<AppState> {
    let executor = ExecutorClient::new(&config);
    let state = build_with_executor(config, executor).await?;
    state.restore_work().await?;
    Ok(state)
}

impl AppState {
    pub(crate) async fn restore_work(&self) -> Result<()> {
        if !self.config.gateway_only {
            crate::agent::turn::recovery::restore_approvals(&self.runtime).await?;
            crate::services::subagents::restore_background(&self.runtime).await?;
        }
        Ok(())
    }
}

pub(crate) async fn build_with_executor(
    config: Config,
    executor: ExecutorClient,
) -> Result<AppState> {
    config.ensure_dirs()?;
    let config = Arc::new(config);
    let db = db::connect(&config).await?;
    if !config.gateway_only {
        crate::services::plugins::load(&config).await;
        let recovered = crate::agent::runtime::recover_turns(&db).await?;
        db::queue::pause_interrupted(&db).await?;
        db::side::recover(&db).await?;
        db::recovery::recover(&db).await?;
        db::teams::recover(&db).await?;
        db::boards::recover(&db).await?;
        db::reports::recover(&db).await?;
        crate::services::alerts::recover_deliveries(&db, &config).await?;
        db::projects::recover(&db, &config).await?;
        db::projects::session::recover(&db).await?;
        db::handoff::expire(&db).await?;
        db::expire_legacy_drafts(&db).await?;
        db::instructions::expire_disabled(&db, &config).await?;
        if recovered > 0 {
            tracing::warn!(recovered, "marked unfinished turns as interrupted");
        }
    }
    let bus = EventBus::new();
    let secrets = SecretStore::new(
        db.clone(),
        config.secrets_key.as_deref(),
        config.secrets_key_previous.as_deref(),
    );
    let providers = ProviderRouter::new(&config);
    let registered = provider_oauth::register_providers(&providers, &db, &config, &secrets).await;
    if registered > 0 {
        tracing::info!(count = registered, "registered OAuth provider profiles");
    }
    let connections =
        crate::services::provider_connections::register_all(&providers, &db, &secrets, &config)
            .await;
    if connections > 0 {
        tracing::info!(
            count = connections,
            "registered console provider connections"
        );
    }
    let memory = MemoryStore::new(config.memory_path(), None);
    let otel = OtelExporter::new(&config);
    if config.secrets_key.is_some() && !secrets.enabled() {
        tracing::warn!("SECRETS_KEY is invalid; secret vault is disabled");
    }
    let mcp =
        McpHub::new(db.clone(), secrets.clone(), executor.clone()).with_config(config.clone());
    let memories = MemoryService::new(db.clone(), config.clone());
    let skills = SkillStore::new(config.skills_dir());
    let registry = Arc::new(ToolRegistry::new(ToolContext {
        config: config.clone(),
        db: db.clone(),
        executor: executor.clone(),
        memory,
        skills,
        mcp: mcp.clone(),
    }));
    let runtime = AgentRuntime::new(
        db.clone(),
        config.clone(),
        bus.clone(),
        providers,
        otel.clone(),
        registry.clone(),
    );
    let host: Arc<dyn crate::agent::tools::ToolHost> = runtime.clone();
    registry.attach_host(host)?;
    let scheduler = Scheduler::new(db.clone(), runtime.clone(), config.clone());
    let scheduler_handle: Arc<dyn crate::agent::tools::SchedulerHandle> = scheduler.clone();
    registry.attach_scheduler(scheduler_handle)?;
    let rate_limiter = Arc::new(RateLimiter::new(
        config.rate_limit_enabled,
        config.pair_rate_limit,
        std::time::Duration::from_secs(config.pair_rate_window_seconds.max(1)),
        config.api_rate_limit,
        std::time::Duration::from_secs(config.api_rate_window_seconds.max(1)),
    ));
    Ok(AppState {
        config,
        db,
        bus,
        runtime,
        scheduler,
        executor,
        browser_control: Default::default(),
        mcp,
        rate_limiter,
        secrets,
        otel,
        memories,
        config_restart_pending: Arc::new(AtomicBool::new(false)),
        config_save_lock: Arc::new(tokio::sync::Mutex::new(())),
        version: env!("CARGO_PKG_VERSION"),
        started_at: Instant::now(),
    })
}
