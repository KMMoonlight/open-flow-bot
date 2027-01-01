# Agent Loop 能力评估

基于 2027-01-01 本地工作区的交互回合、工具执行、子任务和恢复代码。下列优先级是工程判断。对照依据是公开文档，本次没有对不同产品进行实机跑分。

**优先解决长任务里最影响结果的三件事。** 同一份文件被多个操作同时改写时保证顺序，外部操作发出后断线时保留可信回执，助手声称完成时能指出对应的验证结果。

## 已有能力

- [回合循环](../backend-rs/src/agent/turn/core.rs)支持流式响应、工具调用、实时补充、步数限制和暂停检查点。[审批](../backend-rs/src/agent/turn/approval.rs)和[工具策略](../backend-rs/src/agent/policy.rs)处理权限、风险与审批恢复。
- 已有 [todo](../backend-rs/src/agent/tools/schema/todo.json) 和 [goal](../backend-rs/src/agent/tools/goal.rs)，可维护任务清单和目标。[子任务](../backend-rs/src/services/subagents.rs)有前台和后台执行、结构化结果和工作树。普通清单由模型维护。[单聊计划](../backend-rs/src/services/chat_plans.rs)另外绑定用户确认的版本，限制确认前的工具权限。
- [历史处理](../backend-rs/src/agent/turn/lifecycle.rs)有上下文摘要、长工具输出裁剪和调用配对。[执行审阅](../backend-rs/src/services/review/evidence.rs)会在启用时收集部分文件版本和测试证据。

## 实装与验收

下表保留改动前的判断和验收目标。六项已分两批接入，配置及使用路径见[接口参考](reference.md)，本机验证见[验收记录](review-acceptance.md#agent-loop)。

- P0 使用[统一调度和工具回执](../backend-rs/src/agent/turn/execute.rs)、[恢复接口](../backend-rs/src/routes/turns.rs)和[计划证据](../backend-rs/src/services/chat_plans.rs)。普通调用与审批恢复沿用同一套顺序和权限规则。
- P1 使用[任务预算](../backend-rs/src/services/task_budget.rs)、[原文读取](../backend-rs/src/agent/tools/results.rs)和[回放对比](../backend-rs/src/services/replay.rs)。模型对比只展示拟执行操作。

## 第二轮九项改动

优先处理会误报成功、重复执行或覆盖用户文件的问题。以下为本轮接入范围，操作方式见[接口参考](reference.md#turn-pause)，验证范围见[第二轮验收](review-acceptance.md#agent-loop-2)。

| 优先级 | 能力 | 实际行为 |
| --- | --- | --- |
| P0 | [完成检查](../backend-rs/src/agent/turn/acceptance.rs) | 对照目标、真实测试数量和当前文件版本，证据失效时要求复测，修正次数用尽后保留继续位置 |
| P0 | [停止与超时](../backend-rs/src/agent/turn/execute.rs) | 取消传递到子任务和正在运行的工具，缺少外部结果时保留待核对状态 |
| P0 | [跨重启恢复](../backend-rs/src/agent/turn/recovery.rs) | 保存模型决定、审批和工具进度，复用已知回执，恢复未完成的步骤 |
| P0 | [隔离与冲突](../backend-rs/src/agent/turn/changes.rs) | 按版本检查内置写入，隔离并行开发子任务，支持按文件撤销、合并 |
| P1 | [动态计划](../backend-rs/src/agent/turn/planning.rs) | 校验依赖，保留已完成部分，范围变化回到用户确认 |
| P1 | [失败恢复](../backend-rs/src/agent/turn/execute.rs) | 区分限流、临时错误、冲突及授权等原因，限制可自动重试的操作和等待时间 |
| P1 | [长任务交接](../backend-rs/src/agent/turn/handoff.rs) | 从已保存的要求和执行事实生成脱敏摘要，保留原始消息 |
| P1 | [嵌套工具](../backend-rs/src/agent/tools/shell.rs) | 工具桥接调用分别记录权限、预算消耗与执行结果 |
| P1 | [端到端评测](../eval/README.md) | 五个场景共用离线和真实模型入口，核对文件、回执、重试、调用次数、耗时和费用 |

设计参考 [Anthropic 的长任务交接](https://www.anthropic.com/engineering/effective-harnesses-for-long-running-agents)、[Agent 评测](https://www.anthropic.com/engineering/demystifying-evals-for-ai-agents)、[MCP 取消通知](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/cancellation)、[LangGraph 检查点](https://docs.langchain.com/oss/python/langgraph/checkpointers)和 [Claude Code 文件检查点](https://code.claude.com/docs/en/checkpointing)。本项目沿用对话输入和现有审批，计划确认、撤销、合并均可在当前对话完成。

## 改动前的评估

| 优先级 | 当前边界 | 建议改动与验收场景 |
| --- | --- | --- |
| P0 | [批量执行](../backend-rs/src/agent/turn/execute.rs)最多并发 4 个调用，收齐后按原顺序处理结果。排序只能保证展示顺序。通用调度层没有按目标资源排列读写依赖 | 先为同路径写入、重命名和写后读排好顺序。并行保留给相互独立的读取。用同批「写文件 → 读文件」验证读到新版，用不同文件验证仍可并发 |
| P0 | [检查点](../backend-rs/src/db/turns.rs)在工具批次开始前被消费。当前会保守处理结果未知的中断。外部服务已接收、回执尚未持久化时，通用循环无法自动判断是否成功 | 为每个外部写操作保存请求标识、目标和状态。服务支持幂等时沿用原标识，支持查询时先核对回执。模拟两个并行操作中一个已成功、另一个超时，恢复后只处理未完成项。缺少可靠证据时交给本人核对 |
| P0 | [计划进度](../backend-rs/src/agent/turn/planning.rs)校验顺序和结果说明。[结束逻辑](../backend-rs/src/agent/turn/finish.rs)存在验证钩子，仍可能在步骤未全部回报时结束本轮 | 给可验证的步骤关联文件版本、命令退出码或外部回执。把「助手已回报」「已验证」「受阻」分开。模拟测试失败后模型仍声称全部完成，界面应指出失败步骤，保留可继续的位置 |
| P1 | [预算](../backend-rs/src/services/model_budget.rs)和回合限制已有每日额度、最大输出和步数控制。没有看到主任务和它的子任务共同遵守的单任务费用、耗时及各工具调用次数上限 | 用同一个任务预算覆盖主循环、子任务和重试。连续发出相同无效操作时提前停下，说明已经查过的内容。验证并行子任务不会各自花完一份预算 |
| P1 | [工具输出压缩](../backend-rs/src/services/tokens.rs)会把旧结果在模型上下文中截短。原消息仍在，但裁剪标记没有提供按位置重新读取原结果的专用引用 | 给大结果分配按账号隔离的引用，支持按范围、关键词取回。把关键报错放在长日志末尾，压缩后要求助手找回原文，核对无需重跑命令和重复计费 |
| P1 | [分支](../backend-rs/src/services/branches.rs)支持从消息分出对话，已有恢复关注最后一个安全位置。尚缺从任意已保存步骤重放模型决策、比较工具路径的调试入口 | 默认只回放保存的消息和回执。支持固定输入对比不同模型或提示版本，验证调试时不会重新发布、付款或写生产数据 |

## 对照依据

- [GitHub Copilot CLI 的规划模式](https://docs.github.com/en/copilot/concepts/copilot-surfaces/copilot-cli)与 [Claude Code 的权限模式](https://code.claude.com/docs/en/permission-modes)用于核对规划、澄清和确认时机。本项目按只读要求进一步收紧到四种文件读取工具，规划期关闭 Shell 和插件调用。
- [Deep Agents 的任务清单](https://docs.langchain.com/oss/python/deepagents/overview)与[上下文管理](https://docs.langchain.com/oss/python/deepagents/context-engineering)展示了任务跟踪和大结果按需取回的方法。
- [Claude Code 的单次费用上限](https://code.claude.com/docs/en/cli-reference)和 [LangChain 的工具调用上限](https://docs.langchain.com/oss/python/langchain/middleware/built-in)可用于设计预算规则。
- [LangGraph 的检查点重放与分支](https://docs.langchain.com/oss/python/langgraph/use-time-travel)说明从旧节点重放可能再次发出后续请求。外部副作用需要单独设计恢复策略。
