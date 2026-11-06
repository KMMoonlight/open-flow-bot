//! 工具需要的"宿主能力"。
//!
//! 工具里真正需要 `AgentRuntime` / `Scheduler` 的地方只有几处：解析辅助模型用的
//! provider 路由、跑子代理、立即触发一个定时任务。以前这三处把整个 `AgentRuntime`
//! 类型拖进了 `tools/`（`use crate::agent::runtime::AgentRuntime`），而 `runtime`
//! 又持有 `registry`——循环依赖 + 构造顺序隐式耦合。
//!
//! 这里换成三个能力的接口，`tools/` 只依赖这些 trait（外加 `services::subagents`
//! 的数据类型）。实现放在 `agent::runtime`（它本来就依赖 `tools`），方向是单向的。
//!
//! 注意：**没有**借此去掉"先建 registry、后 attach 宿主"的顺序依赖——那需要把能力
//! 改成每次调用注入，要动 60 多个工具入口。这一层能做到的是：依赖从具体类型变成
//! 接口，并且 attach 失败可见（见 `ToolRegistry::attach_*`）。

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;

use crate::agent::providers::ProviderRouter;
use crate::services::subagents::{SubagentError, SubagentResult, SubagentTask};

/// 工具侧需要的 boxed future。仓库没有 `async_trait` 依赖，为三个 trait 引入它不划算。
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// 一次子代理调用需要的全部上下文（拥有所有权，省掉与 trait 对象的生命周期纠缠）。
///
/// 同一个结构体服务两条路径：批量（`tasks` 非空）与单次（`goal` 非空）。
/// **批量路径不读 `goal`**，调用方传空串即可；反过来单次路径不读 `tasks`。
/// 没有拆成两个结构体是因为两条路径的其余六个字段完全相同，拆开要在工具侧
/// 写两遍构造逻辑，得不偿失——但新增字段时务必想清楚它属于哪条路径。
#[derive(Clone)]
pub struct SubagentCall {
    /// 单次路径的目标。批量路径忽略。
    pub goal: String,
    /// 批量路径的任务列表。单次路径为空。
    pub tasks: Vec<SubagentTask>,
    pub output_schema: Option<Value>,
    /// 后台跑：立刻返回 run id，不阻塞当前轮。
    pub background: bool,
    pub parent_conversation_id: Option<String>,
    pub parent_turn_id: Option<String>,
    pub user_id: String,
    pub bot_id: String,
}

/// 工具可以调用的宿主能力。
pub trait ToolHost: Send + Sync {
    /// 进程级 provider 路由（含 OAuth 注册的 provider）。辅助模型调用要用它，
    /// 否则会退化成一个只看环境变量的 `ProviderRouter`。
    fn providers(&self) -> Arc<ProviderRouter>;

    /// 批量跑子代理。`self: Arc<Self>` 是必要的：后台模式要 `tokio::spawn` 持有
    /// 宿主的强引用。
    fn run_subagent_tasks(
        self: Arc<Self>,
        call: SubagentCall,
    ) -> BoxFuture<'static, Result<Vec<Result<SubagentResult, SubagentError>>, SubagentError>>;

    /// 跑单个子代理。
    fn run_subagent(
        self: Arc<Self>,
        call: SubagentCall,
    ) -> BoxFuture<'static, Result<SubagentResult, SubagentError>>;
}

/// 定时任务的即时触发能力。
///
/// 与 `ToolHost` 分开：调度器是独立对象（`Scheduler`），生命周期和 runtime 不绑定，
/// 而且部分部署（只跑 API 不跑调度）可能永远不 attach。
///
/// 错误类型与 `ToolHost` 不一致（这里转发 `anyhow`，`ToolHost` 转发
/// `subagents::SubagentError`）：两者各自转发下层既有签名，没有做统一包装。
/// 将来若要给"工具侧能力接口"定统一错误约定，这里是第一个要改的地方。
pub trait SchedulerHandle: Send + Sync {
    fn run_job_now<'a>(
        &'a self,
        job_id: &'a str,
        trigger: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<Value>>>;
}
