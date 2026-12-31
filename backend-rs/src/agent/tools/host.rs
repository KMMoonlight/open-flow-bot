use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;

use crate::agent::providers::ProviderRouter;
use crate::services::subagents::{SubagentError, SubagentResult, SubagentTask};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone)]
pub struct SubagentCall {
    pub goal: String,
    pub tasks: Vec<SubagentTask>,
    pub output_schema: Option<Value>,
    pub background: bool,
    pub parent_conversation_id: Option<String>,
    pub parent_turn_id: Option<String>,
    pub user_id: String,
    pub bot_id: String,
}

pub trait ToolHost: Send + Sync {
    fn providers(&self) -> Arc<ProviderRouter>;

    fn run_subagent_tasks(
        self: Arc<Self>,
        call: SubagentCall,
    ) -> BoxFuture<'static, Result<Vec<Result<SubagentResult, SubagentError>>, SubagentError>>;

    fn run_subagent(
        self: Arc<Self>,
        call: SubagentCall,
    ) -> BoxFuture<'static, Result<SubagentResult, SubagentError>>;
}

pub trait SchedulerHandle: Send + Sync {
    fn run_checked_job<'a>(
        &'a self,
        job: &'a crate::services::jobs::JobRow,
        trigger: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<Value>>> {
        self.run_job_now(&job.id, trigger)
    }

    fn run_job_now<'a>(
        &'a self,
        job_id: &'a str,
        trigger: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<Value>>>;
}
