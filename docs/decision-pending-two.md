# 两项待决策事项（#11 TurnQueue、#15 Python 原型）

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

### 我的建议：**A + C**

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

### 我的建议：**B**

理由：保留 git 历史、路径自带"归档"语义、不影响任何构建；且比 A 强——**A 的"冻结"只是
一句话，B 的"归档"是目录结构本身在说话**。D 看似干净，但它把"对照历史行为"这个能力删了，
而当初保留它就是为了这个。

---

## 需要你选

- #11：A（抽象接口，半天）／ B（心跳认领，2–3 天）／ C（不做，写明选择）
- #15：A（现状）／ B（归档目录）／ C（独立分支）／ D（删除）

选完我按结果执行；两项都不选也可以，那就保持"待决策"并在 backlog 里注明原因。
