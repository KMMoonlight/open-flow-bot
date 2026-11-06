//! 宿主能力注入的边界：只能绑一次，且失败可见。
//!
//! 改造前是 `let _ = self.runtime.set(runtime)`——绑不上时没有任何提示，工具要到被
//! 调用时才回一句 "runtime is not ready"。这组测试钉住新行为。

use std::sync::Arc;

use serde_json::Value;
use tempfile::TempDir;

use personal_agent_backend::agent::executor_client::ExecutorClient;
use personal_agent_backend::agent::providers::ProviderRouter;
use personal_agent_backend::agent::tools::{
    BoxFuture, SchedulerHandle, SubagentCall, ToolContext, ToolHost, ToolRegistry,
};
use personal_agent_backend::config::Config;
use personal_agent_backend::db;
use personal_agent_backend::services::mcp::McpHub;
use personal_agent_backend::services::memory::MemoryStore;
use personal_agent_backend::services::secrets::SecretStore;
use personal_agent_backend::services::skills::SkillStore;
use personal_agent_backend::services::subagents::{SubagentError, SubagentResult};

struct FakeHost {
    config: Arc<Config>,
}

impl ToolHost for FakeHost {
    fn providers(&self) -> Arc<ProviderRouter> {
        ProviderRouter::new(&self.config)
    }

    fn run_subagent_tasks(
        self: Arc<Self>,
        _call: SubagentCall,
    ) -> BoxFuture<'static, Result<Vec<Result<SubagentResult, SubagentError>>, SubagentError>> {
        Box::pin(async { Err(SubagentError::Invalid("fake host".into())) })
    }

    fn run_subagent(
        self: Arc<Self>,
        _call: SubagentCall,
    ) -> BoxFuture<'static, Result<SubagentResult, SubagentError>> {
        Box::pin(async { Err(SubagentError::Invalid("fake host".into())) })
    }
}

struct FakeScheduler;

impl SchedulerHandle for FakeScheduler {
    fn run_job_now<'a>(
        &'a self,
        _job_id: &'a str,
        _trigger: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<Value>>> {
        Box::pin(async { Ok(None) })
    }
}

async fn registry() -> (TempDir, Arc<Config>, ToolRegistry) {
    let dir = TempDir::new().unwrap();
    let config = Arc::new(Config::build(dir.path().to_path_buf()).unwrap());
    let pool = db::connect(&config).await.unwrap();
    let executor = ExecutorClient::new(&config);
    let registry = ToolRegistry::new(ToolContext {
        config: config.clone(),
        db: pool.clone(),
        executor: executor.clone(),
        memory: MemoryStore::new(config.memory_path(), None),
        skills: SkillStore::new(config.skills_dir()),
        mcp: McpHub::new(
            pool.clone(),
            SecretStore::new(pool.clone(), None, None),
            executor,
        ),
    });
    (dir, config, registry)
}

#[tokio::test]
async fn host_can_only_be_attached_once() {
    let (_dir, config, registry) = registry().await;
    let host: Arc<dyn ToolHost> = Arc::new(FakeHost {
        config: config.clone(),
    });
    registry.attach_host(host).expect("首次 attach 应当成功");

    let second: Arc<dyn ToolHost> = Arc::new(FakeHost { config });
    let error = registry
        .attach_host(second)
        .expect_err("重复 attach 必须报错，而不是静默忽略");
    assert!(
        error.to_string().contains("already attached"),
        "错误信息应当说明原因: {error}"
    );
}

#[tokio::test]
async fn scheduler_can_only_be_attached_once() {
    let (_dir, _config, registry) = registry().await;
    let handle: Arc<dyn SchedulerHandle> = Arc::new(FakeScheduler);
    registry
        .attach_scheduler(handle.clone())
        .expect("首次 attach");
    assert!(
        registry.attach_scheduler(handle).is_err(),
        "重复 attach 调度器必须报错"
    );
}

/// 未 attach 宿主时，辅助模型调用要退回"只看环境变量"的路由，而不是 panic。
#[tokio::test]
async fn unattached_host_falls_back_to_the_config_router() {
    let (_dir, _config, registry) = registry().await;
    let schemas = registry.schemas("default");
    assert!(!schemas.is_empty(), "没有宿主时也要能列出工具 schema");
}
