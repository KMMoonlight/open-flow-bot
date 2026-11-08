# 两项待决策事项（#11 TurnQueue、#15 Python 原型）

> **状态**：#15 已由用户决定 **D（彻底删除）** 并于 2026-11 执行完毕。下面 #15 一节保留原文
> 作为决策记录。**#11 仍待决策。**

这两项都标着「待决策」，因为方案有实际取舍，不该单方面拍板。下面把**实测事实**和
**每个方案要付的代价**摊开，请选一个方向。

---

## #11：turn 执行的可扩展性（TurnQueue）

### 现状（实测）

```rust
// backend-rs/src/agent/runtime.rs:103
pub fn start_turn(self: &Arc<Self>, turn_id: String) {
    let runtime = self.clone();
    tokio::spawn(async move {          // 进程内 spawn，fire-and-forget
        if let Err(error) = runtime.run_turn(&turn_id).await { ... }
    });
}
```

| 事实 | 位置 |
|---|---|
| `start_turn` 有 **5 个调用点**（API / webhook / 调度器 / 子代理等） | `grep start_turn` |
| `run_turn` 有 **9 个调用点**（含测试与内联执行） | `grep run_turn` |
| 启动时 `recover_turns` 把 `queued`/`running` 一律标成 `interrupted`，**无法续跑** | `db/turns.rs::recover_interrupted` |
| 并发上限靠**进程内** `TURN_CREATE_LOCK` 串行"查活跃数 → 插入" | `agent/runtime.rs:51` |
| SQLite 连接池 `max_connections(5)`、单写者 | `db/mod.rs:55` |

**能验证的实际缺陷**：两个 API 实例同时运行时，`TURN_CREATE_LOCK` 只在各自进程内生效，
所以 `max_concurrent_turns_per_user` **可以被突破**。这不是理论问题，是当前代码的语义。

### 方案

| | 做什么 | 代价 | 得到什么 |
|---|---|---|---|
| **A. 只抽象接口** | 抽 `trait TurnQueue { fn enqueue(&self, turn_id) }`，实现仍是内存 spawn | ~半天，5 个调用点改一行，**行为零变化** | 将来换实现不用动 `run_turn`；但**不解决任何当前缺陷** |
| **B. 接口 + 心跳认领** | A + `turns` 表加 `heartbeat_at`/`claimed_by`；`recover` 只回收心跳超时的；认领用条件 UPDATE 抢占 | 迁移 + 抢占逻辑 + 并发测试 + 与 `TURN_CREATE_LOCK` 的关系重定，**约 2–3 天** | 支持多实例；崩溃后能续跑（至少能安全重跑） |
| **C. 不做，写明是选择** | 文档明确"单实例部署是有意选择"，把限制写在 README 与运维文档 | 半小时 | 0 债务、0 风险；但多实例需求出现时要重来 |

### 实际决定：**A + C**（2026-11，已执行）

用户按建议选了 A + C，两项都做完了：

**A（抽接口）** — `agent::runtime::TurnQueue` trait + `InProcessQueue` 默认实现；
`AgentRuntime::with_queue()` 可注入。`start_turn` 改为 `self.queue.enqueue(self, turn_id)`，
**五个调用点一行没动**，行为与改造前一致（仍然是进程内 spawn，不追踪进度、不重试）。
测试 `start_turn_goes_through_the_injected_queue` 注入一个只记录的队列，验证 `start_turn`
确实走它——把 `start_turn` 改回直接 spawn，这条测试立刻红（已验证）。

**C（写明是选择）** — 三处文档写清单实例是**有意选择**而不是欠账：`docs/reference.md`
新增「单实例部署（有意选择，不是"还没做"）」一节（含两个具体后果与将来的迁移路径）、
`DEPLOY.md` 新增「只跑一个 `api` 实例」、`README.md` 的「还没做」列表里移出"水平扩展"
并链到那节。

所以 #11 **结项**，但结的是"留出替换点 + 把限制写成明确选择"，**不是"支持多实例"**。
多实例仍然没做，且按上面的分析，它需要的是先换状态层。

### 当初的建议（存档）

理由：**B 是为"多实例"这个还没发生的前提付费**，而 SQLite 单写者已经把这收益压得很低
——即使多个 API 实例，写仍然串行。真正会痛的是"崩溃后续跑"，而它需要的是回合级幂等
（重放安全），不是队列本身。

所以：先花半天做 A 留出接口，同时把"单实例"写成明确选择（C）。**如果确实要上多实例，
那就不是加个队列能解决的**，得先换掉 SQLite 或做读写分离——那时 A 抽出的接口正好用得上。

---

## #15：Python 原型（4,781 行）

### 现状（实测）

| 事实 | 数值 |
|---|---|
| `backend/` Python | **4,459 行** / 248K |
| `executor/` Python | **322 行** / 164K |
| 最近一次改动 | `b2397b4 feat(web): 专注 Web 并拆分用户端与管理后台`（之后冻结） |
| 冻结声明 | `backend-rs/README.md:199`「新功能只进 backend-rs……不接受功能修复」 |
| 引用它的地方 | `docker-compose.python.yml`、`backend-rs/README.md`×2、`design/two-tier-architecture.md:93`、`docs/reference.md`×2 |

它现在的价值只有一个：**对照历史行为**。它不再被部署，也不再接受修复。

### 方案

| | 做什么 | 代价 | 风险 |
|---|---|---|---|
| **A. 保持现状** | 什么都不动（已冻结 + 文档写明） | 0 | 新人困惑；依赖扫描/CVE 告警会一直指向它；"冻结"靠自觉 |
| **B. 移到 `archive/python-prototype/`** | 两条 `git mv`，更新 6 处引用 | 一次性的路径调整 | 几乎为零；git 历史保留 |
| **C. 移出主仓（独立分支）** | 从 main 删除，内容留在 `python-prototype` 分支 | 需要分支保护说明 + 文档指引 | `docker-compose.python.yml` 失效；想对照时要切分支 |
| **D. 彻底删除** | 删掉 | 0 | **失去行为对照**——而这是它唯一的存在理由 |

### 实际选择：**D（彻底删除）**，2026-11 执行

用户决定删除。**删除不丢历史**：63 个文件都还在 git 里，`git show <commit>^:backend/app/agent/loop.py`
随时可查——所以"对照历史行为"这个能力并没有真的消失，只是从工作树移到了 git 对象里。
这也是 D 比我原先估计更划算的原因：我当初把"删掉"等同于"失去对照能力"，那是不准确的。

执行内容：删除 `backend/`、`executor/`、`docker-compose.python.yml`；更新 6 处文档引用；
`backend-rs/README.md` 补上"用 git 查历史"的具体命令。

---

## 需要你选

- #11：A（抽象接口，半天）／ B（心跳认领，2–3 天）／ C（不做，写明选择）
- #15：A（现状）／ B（归档目录）／ C（独立分支）／ D（删除）

选完我按结果执行；两项都不选也可以，那就保持"待决策"并在 backlog 里注明原因。

---

## 附：如果不做，会怎样（这一节是给"保持现状"算账）

上面列的是"做了要付什么"。这一节算另一边：**什么都不做，成本是什么**。两项都附实测。

### #11 保持单实例

| 现状 | 后果 |
| --- | --- |
| `recover_interrupted` 把 `queued`/`running` 一律标成 `interrupted`（错误文案 `server restarted`） | **重启即丢正在进行的那一轮**。对话历史还在，但模型已经跑过的那部分不做，用户要重发。 |
| `TURN_CREATE_LOCK` 是 `tokio::sync::Mutex`（进程内，7 处引用） | 两个 API 副本同时跑时 `MAX_CONCURRENT_TURNS_PER_USER`（默认 4）**可以被突破**，实际上限变成 `4 × 副本数`。 |
| SQLite `max_connections(5)`、单写者 | 多副本时写依然串行，**加副本的吞吐收益本来就有限**。 |

判断的关键不是"能不能上多实例"，而是**你现在有没有重启丢回合的痛**：
- 如果部署是"一个容器 + 偶尔 `docker compose restart`"，丢一轮是可以接受的——那 **C（不做）就是对的**。
- 如果用户会抱怨"跑到一半没了"，那要的是**回合级幂等/续跑**，不是队列。A 只是留接口，解决不了这个。

### #15 保留 Python 原型

| 实测事实 | 后果 |
| --- | --- |
| `backend/` 248K + `executor/` 164K ≈ **412K**；`backend/` 4,459 行、`executor/` 322 行 | 占空间可以忽略；真正的问题在下面。 |
| **CI 三个 job（backend / admin / web）都不构建它** | 它**不在任何验证里**。`docker-compose.python.yml` 现在能不能起来，没人知道——**它可能已经跑不起来了**。 |
| 依赖用 `>=` 无上界（`fastapi>=0.115` 等 8 个） | 谁真去 `pip install` 会拿到当时的任意新版本。**这份"参考"的行为不一定还是当初那个行为**。 |
| 6 个文件引用它（`README.md`、`docs/reference.md`、`design/`、`backend-rs/README.md` 等） | 每处都要写"已冻结"来解释为什么它还在。 |

**最要紧的一条**：它的存在理由是"对照历史行为"，但它**不在 CI 里、依赖无上界**——
所以它作为"参考"的可靠性是**没有保障的**。这与"留着有用"是矛盾的。

如果只是想留个存档，**B（移到 `archive/`）的成本是两条 `git mv` + 6 处文档改路径**；
如果留着是为了"以后可能拿它跑起来做对比"，**得先把它挪进 CI 或者钉死依赖**——否则那个
用途是假想的。
