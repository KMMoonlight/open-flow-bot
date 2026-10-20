use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use sqlx::SqlitePool;

use crate::agent::executor_client::ExecutorClient;
use crate::agent::providers::build_provider;
use crate::agent::runtime::AgentRuntime;
use crate::agent::tools::{ToolContext, ToolRegistry};
use crate::config::Config;
use crate::db;
use crate::events::EventBus;
use crate::services::mcp::McpHub;
use crate::services::memory::MemoryStore;
use crate::services::scheduler::Scheduler;
use crate::services::skills::SkillStore;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: SqlitePool,
    pub bus: EventBus,
    pub runtime: Arc<AgentRuntime>,
    pub scheduler: Arc<Scheduler>,
    pub executor: ExecutorClient,
    pub mcp: McpHub,
    pub version: &'static str,
    pub started_at: Instant,
}

pub async fn build_state(config: Config) -> Result<AppState> {
    config.ensure_dirs()?;
    let config = Arc::new(config);
    let db = db::connect(&config).await?;
    let bus = EventBus::new();
    let provider = build_provider(&config);
    let executor = ExecutorClient::new(&config);
    let memory = MemoryStore::new(config.memory_path(), None);
    let mcp = McpHub::new(db.clone());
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
        provider,
        registry.clone(),
    );
    registry.attach_runtime(runtime.clone());
    let scheduler = Scheduler::new(db.clone(), runtime.clone(), config.clone());
    Ok(AppState {
        config,
        db,
        bus,
        runtime,
        scheduler,
        executor,
        mcp,
        version: env!("CARGO_PKG_VERSION"),
        started_at: Instant::now(),
    })
}
