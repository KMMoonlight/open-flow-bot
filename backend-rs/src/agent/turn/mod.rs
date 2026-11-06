//! turn 生命周期的分阶段实现。
//!
//! `run_loop` 只保留"读 plan → 循环 → 收尾"的骨架；准备、执行、收尾各自在子模
//! 块里，边界见 `docs/refactor-batch-2.md`。

pub(crate) mod approval;
pub(crate) mod core;
pub(crate) mod execute;
pub(crate) mod finish;
pub(crate) mod hooks;
pub(crate) mod lifecycle;
pub(crate) mod persist;
pub(crate) mod plan;
pub(crate) mod step;
pub(crate) mod stream;

pub(crate) use approval::{ApprovalInputs, Resolved};
pub(crate) use execute::ExecEnd;
pub(crate) use finish::{StepEnd, StepOutcome};
pub(crate) use persist::{PersistInputs, StepFlow};
pub(crate) use plan::TurnPlan;
