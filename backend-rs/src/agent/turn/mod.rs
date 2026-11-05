//! turn 生命周期的分阶段实现。
//!
//! `run_loop` 只保留"读 plan → 循环 → 收尾"的骨架；准备、provider 调用、审批
//! 决议、执行、收尾各自在子模块里，边界见 `docs/refactor-batch-2.md`。

pub(crate) mod plan;

pub(crate) use plan::TurnPlan;
