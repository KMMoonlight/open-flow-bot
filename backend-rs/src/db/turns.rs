//! `turns` 表的全部读写。
//!
//! `turns` 是 turn 状态机的持久化载体：`queued → running → waiting_approval →
//! running → completed | failed | cancelled | interrupted`。状态目前仍是
//! `TEXT`（enum 化在 PR 1.3），因此本模块把状态字面量集中在这里，避免散落到
//! 各个调用点。
//!
//! `turns` 表被 0001 / 0005 / 0006 / 0020 / 0033 / 0036 六个迁移改过，
//! [`COLUMNS`] 必须与 `PRAGMA table_info(turns)` 完全一致，改动时同步更新；
//! `columns_match_schema` 测试会拦住漏列。

use sqlx::SqlitePool;

use super::models::TurnRow;
use super::status::TurnStatus;

/// `SELECT *` 的显式替代。字段顺序与 [`TurnRow`] 的声明顺序一致。
pub const COLUMNS: &str = "id, conversation_id, user_id, bot_id, status, client_msg_id, origin, \
    pending_calls_json, cancel_requested, error, workspace_subdir, system_prompt, \
    model_override, provider_override, created_at, started_at, finished_at, \
    input_tokens, output_tokens, total_tokens, cost_usd";

/// 一个会话同时只允许一个活跃 turn（部分唯一索引 `idx_turns_one_active`）。
/// 索引定义里写的就是这三个字面量，改状态名必须同时改迁移。
const ACTIVE: &str = "('queued', 'running', 'waiting_approval')";

/// 新建一个 queued turn 需要的字段。
///
/// `system_prompt` / `provider_override` / `model_override` 只有 OpenAI 兼容
/// 入口会填；其余来源留空。
pub struct NewTurn<'a> {
    pub id: &'a str,
    pub conversation_id: &'a str,
    pub user_id: &'a str,
    pub bot_id: &'a str,
    pub client_msg_id: Option<&'a str>,
    pub origin: &'a str,
    pub system_prompt: Option<&'a str>,
    pub provider_override: Option<&'a str>,
    pub model_override: Option<&'a str>,
    /// 写入 `created_at` 的时间戳。由调用方提供而不是内部取，因为同一个时间戳
    /// 往往还要写进会话的 `updated_at` 与事件里，必须完全一致。
    pub created_at: &'a str,
}

// ---------------------------------------------------------------- 读取

pub async fn get(db: &SqlitePool, id: &str) -> Result<Option<TurnRow>, sqlx::Error> {
    let sql = format!("SELECT {COLUMNS} FROM turns WHERE id = ?");
    sqlx::query_as(&sql).bind(id).fetch_optional(db).await
}

/// 按 id 取 turn，并校验归属。用于所有面向用户的单 turn 接口。
pub async fn get_for_user(
    db: &SqlitePool,
    id: &str,
    user_id: &str,
) -> Result<Option<TurnRow>, sqlx::Error> {
    let sql = format!("SELECT {COLUMNS} FROM turns WHERE id = ? AND user_id = ?");
    sqlx::query_as(&sql)
        .bind(id)
        .bind(user_id)
        .fetch_optional(db)
        .await
}

/// 批量取 turn（增量同步用）。空输入直接返回空，避免拼出 `IN ()`。
pub async fn get_many(db: &SqlitePool, ids: &[String]) -> Result<Vec<TurnRow>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let placeholders = vec!["?"; ids.len()].join(",");
    let sql = format!("SELECT {COLUMNS} FROM turns WHERE id IN ({placeholders})");
    let mut request = sqlx::query_as::<_, TurnRow>(&sql);
    for id in ids {
        request = request.bind(id);
    }
    request.fetch_all(db).await
}

/// 幂等重试用：同一会话里相同 `client_msg_id` 的 turn。
pub async fn find_by_client_msg_id(
    db: &SqlitePool,
    conversation_id: &str,
    client_msg_id: &str,
) -> Result<Option<TurnRow>, sqlx::Error> {
    let sql =
        format!("SELECT {COLUMNS} FROM turns WHERE conversation_id = ? AND client_msg_id = ?");
    sqlx::query_as(&sql)
        .bind(conversation_id)
        .bind(client_msg_id)
        .fetch_optional(db)
        .await
}

/// 会话当前活跃的 turn id。调度器与心跳用它判断"是否正忙"。
pub async fn active_id(
    db: &SqlitePool,
    conversation_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    let sql = format!(
        "SELECT id FROM turns WHERE conversation_id = ? AND status IN {ACTIVE} ORDER BY created_at DESC LIMIT 1"
    );
    sqlx::query_scalar(&sql)
        .bind(conversation_id)
        .fetch_optional(db)
        .await
}

/// 某用户名下活跃 turn 数量。并发上限用它判定。
pub async fn count_active_for_user(db: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    let sql = format!("SELECT COUNT(*) FROM turns WHERE user_id = ? AND status IN {ACTIVE}");
    sqlx::query_scalar(&sql).bind(user_id).fetch_one(db).await
}

pub async fn count_for_user(db: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM turns WHERE user_id = ?")
        .bind(user_id)
        .fetch_one(db)
        .await
}

pub async fn count_all(db: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM turns")
        .fetch_one(db)
        .await
}

/// 全实例正在跑的 turn 数（Prometheus 指标用）。
pub async fn count_running(db: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM turns WHERE status = 'running'")
        .fetch_one(db)
        .await
}

/// 某用户从 `since` 起累计消耗的 token。日预算用它。
pub async fn tokens_since(db: &SqlitePool, user_id: &str, since: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COALESCE(SUM(total_tokens), 0) FROM turns WHERE user_id = ? AND created_at >= ?",
    )
    .bind(user_id)
    .bind(since)
    .fetch_one(db)
    .await
}

/// 某用户的 `(tokens, cost_usd)` 总额。
pub async fn totals_for_user(db: &SqlitePool, user_id: &str) -> Result<(i64, f64), sqlx::Error> {
    sqlx::query_as(
        "SELECT COALESCE(SUM(total_tokens), 0), CAST(COALESCE(SUM(cost_usd), 0) AS REAL) FROM turns WHERE user_id = ?",
    )
    .bind(user_id)
    .fetch_one(db)
    .await
}

/// 全实例的 `(tokens, cost_usd)` 总额。
pub async fn totals_all(db: &SqlitePool) -> Result<(i64, f64), sqlx::Error> {
    sqlx::query_as(
        "SELECT COALESCE(SUM(total_tokens), 0), CAST(COALESCE(SUM(cost_usd), 0) AS REAL) FROM turns",
    )
    .fetch_one(db)
    .await
}

pub async fn status_of(db: &SqlitePool, id: &str) -> Result<Option<TurnStatus>, sqlx::Error> {
    sqlx::query_scalar("SELECT status FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

/// `(status, error)`，OpenAI 兼容入口解析失败原因时用。
pub async fn status_and_error_of(
    db: &SqlitePool,
    id: &str,
) -> Result<Option<(TurnStatus, Option<String>)>, sqlx::Error> {
    sqlx::query_as("SELECT status, error FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

/// turn 的来源（`interactive` / `job` / `webhook` / `heartbeat` / `subagent` …）。
/// 审批策略据此判断是否属于无人值守，因此必须从库里读而不是靠调用方传。
pub async fn origin_of(db: &SqlitePool, id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT origin FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn cancel_requested(db: &SqlitePool, id: &str) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT cancel_requested FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn conversation_id_of(db: &SqlitePool, id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT conversation_id FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

/// `(bot_id, conversation_id, workspace_subdir)`：执行审批动作时需要的执行域。
pub async fn execution_scope_of(
    db: &SqlitePool,
    id: &str,
) -> Result<Option<(String, String, Option<String>)>, sqlx::Error> {
    sqlx::query_as("SELECT bot_id, conversation_id, workspace_subdir FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

// ---------------------------------------------------------------- 写入
//
// 以下函数都接受任意 executor：同一个函数既能接 `&SqlitePool`，也能接调用方
// 事务里的 `&mut *tx`，调用点不必为了分层而拆事务。

/// 插入一个 `queued` turn。
pub async fn insert_queued<'e, E>(executor: E, turn: NewTurn<'_>) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, client_msg_id, origin, system_prompt, provider_override, model_override, created_at) VALUES(?, ?, ?, ?, 'queued', ?, ?, ?, ?, ?, ?)",
    )
    .bind(turn.id)
    .bind(turn.conversation_id)
    .bind(turn.user_id)
    .bind(turn.bot_id)
    .bind(turn.client_msg_id)
    .bind(turn.origin)
    .bind(turn.system_prompt)
    .bind(turn.provider_override)
    .bind(turn.model_override)
    .bind(turn.created_at)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

/// 从会话行派生一个 `queued` turn（重新生成回答时用）。
///
/// 归属字段取自 `conversations` 而不是调用方，`user_id` 条件保证不会给别人的
/// 会话插 turn。
pub async fn insert_queued_from_conversation<'e, E>(
    executor: E,
    turn_id: &str,
    conversation_id: &str,
    user_id: &str,
    client_msg_id: &str,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    // 唯一允许内部取时间的写入：调用方（重新生成回答）不需要这个时间戳做别的
    // 事，语句本身就是一条自包含的 INSERT ... SELECT。
    let created = crate::db::now_iso();
    let result = sqlx::query(
        "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, client_msg_id, origin, created_at) SELECT ?, id, user_id, bot_id, 'queued', ?, 'interactive', ? FROM conversations WHERE id = ? AND user_id = ?",
    )
    .bind(turn_id)
    .bind(client_msg_id)
    .bind(&created)
    .bind(conversation_id)
    .bind(user_id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

/// `queued → running`。
///
/// 带 `status = 'queued'` 谓词：重复调度或已被取消的 turn 不会被重新拉起来。
/// 调用方仍应先用 [`get`] 校验状态，这个谓词是最后一道兜底（返回 0 表示没抢到）。
pub async fn mark_running<'e, E>(executor: E, id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET status = 'running', started_at = ? WHERE id = ? AND status = 'queued'",
    )
    .bind(crate::db::now_iso())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

/// 等待审批：保存待执行的调用并把状态推到 `waiting_approval`。
pub async fn suspend<'e, E>(executor: E, id: &str, pending_json: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET status = 'waiting_approval', pending_calls_json = ? WHERE id = ?",
    )
    .bind(pending_json)
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

/// 审批结束后恢复执行。只对 `waiting_approval` 生效，否则视为并发竞争并跳过。
pub async fn resume<'e, E>(executor: E, id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET status = 'running', pending_calls_json = NULL, started_at = COALESCE(started_at, ?) WHERE id = ? AND status = 'waiting_approval'",
    )
    .bind(crate::db::now_iso())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

/// 成功落终态。**不碰 `error` 列**：成功路径不应该把历史 error 抹成 NULL。
pub async fn mark_completed<'e, E>(executor: E, id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("UPDATE turns SET status = 'completed', finished_at = ? WHERE id = ?")
        .bind(crate::db::now_iso())
        .bind(id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

/// 落 `cancelled` 终态：**不碰 `error` 列**，也**不置 `cancel_requested`**
/// （置位是用户主动取消的语义，见 [`cancel`]）。
pub async fn mark_cancelled<'e, E>(executor: E, id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("UPDATE turns SET status = 'cancelled', finished_at = ? WHERE id = ?")
        .bind(crate::db::now_iso())
        .bind(id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

/// 失败落终态，写入失败原因。
pub async fn mark_failed<'e, E>(executor: E, id: &str, error: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result =
        sqlx::query("UPDATE turns SET status = 'failed', error = ?, finished_at = ? WHERE id = ?")
            .bind(error)
            .bind(crate::db::now_iso())
            .bind(id)
            .execute(executor)
            .await?;
    Ok(result.rows_affected())
}

/// 用户主动取消：置 `cancel_requested` 并同步落 `cancelled`。
///
/// `only_if_active` 用于后台路径（调度器、子代理清理），避免把已经落终态的
/// turn 覆盖成 cancelled；用户点击取消时不需要这个保护，接口层已经校验过归属。
pub async fn cancel<'e, E>(
    executor: E,
    id: &str,
    at: &str,
    only_if_active: bool,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let sql = if only_if_active {
        format!(
            "UPDATE turns SET cancel_requested = 1, status = 'cancelled', finished_at = ? WHERE id = ? AND status IN {ACTIVE}"
        )
    } else {
        "UPDATE turns SET cancel_requested = 1, status = 'cancelled', finished_at = ? WHERE id = ?"
            .to_string()
    };
    let result = sqlx::query(&sql)
        .bind(at)
        .bind(id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

/// 运行时崩溃兜底：把仍在活跃状态的 turn 标记为失败。
///
/// `error` 用 `COALESCE` 保留已有信息，避免覆盖更具体的失败原因。
pub async fn fail_if_active<'e, E>(executor: E, id: &str, error: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET status = 'failed', error = COALESCE(error, ?), finished_at = ? WHERE id = ? AND status IN ('queued','running')",
    )
    .bind(error)
    .bind(crate::db::now_iso())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn add_usage<'e, E>(
    executor: E,
    id: &str,
    input: i64,
    output: i64,
    total: i64,
    cost_usd: f64,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET input_tokens = ?, output_tokens = ?, total_tokens = ?, cost_usd = ? WHERE id = ?",
    )
    .bind(input)
    .bind(output)
    .bind(total)
    .bind(cost_usd)
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

/// 子代理 worktree 隔离：把 turn 的执行目录改到 `.worktrees/<name>`。
pub async fn set_workspace_subdir<'e, E>(
    executor: E,
    id: &str,
    subdir: &str,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("UPDATE turns SET workspace_subdir = ? WHERE id = ?")
        .bind(subdir)
        .bind(id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

/// 删除一个还没开始的 turn（调度器在「抢到锁但发现被取消」时回收）。
pub async fn delete_queued<'e, E>(executor: E, id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("DELETE FROM turns WHERE id = ? AND status = 'queued'")
        .bind(id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

/// 进程启动时清理无法存活的 turn。
///
/// 进程内的 turn 不能跨重启续跑，因此 `queued` / `running` 一律标记为
/// `interrupted`；`waiting_approval` 只有在没有任何 pending 审批时才是坏状态
/// （有 pending 的可以靠审批恢复）。返回被标记的行数。
///
/// 审批表的清理见 [`cancel_pending_approvals_for_live_turns`]：调用方按
/// 「先取消 pending 审批、再标记 turn」的顺序执行，与历史行为一致。
pub async fn cancel_pending_approvals_for_live_turns(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    // 启动恢复流程的一环：pending 审批只对还能恢复的 turn 有意义，而
    // `queued` / `running` 的 turn 跨进程一定救不回来。这条语句改的是 approvals
    // 表，但谓词是 turn 状态，所以与 `recover_interrupted` 放在一起——状态字面量
    // 就不必泄漏到 `agent/runtime.rs`。
    let result = sqlx::query(
        "UPDATE approvals SET status = 'cancelled' WHERE status = 'pending' AND turn_id IN (SELECT id FROM turns WHERE status IN ('queued', 'running'))",
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

pub async fn recover_interrupted(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE turns SET status = 'interrupted', error = COALESCE(error, 'server restarted'), finished_at = ? WHERE status IN ('queued', 'running') OR (status = 'waiting_approval' AND NOT EXISTS (SELECT 1 FROM approvals WHERE approvals.turn_id = turns.id AND approvals.status = 'pending'))",
    )
    .bind(crate::db::now_iso())
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::status::TurnStatus;

    async fn pool() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES('conv-1', 'user-1', 'bot-1', 'title', 'now', 'now')",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    /// 每个 turn 用独立的 `client_msg_id`，避免撞 `(conversation_id,
    /// client_msg_id)` 唯一约束。
    fn new_turn(id: &str) -> NewTurn<'_> {
        NewTurn {
            id,
            conversation_id: "conv-1",
            user_id: "user-1",
            bot_id: "bot-1",
            client_msg_id: Some(id),
            origin: "interactive",
            system_prompt: None,
            provider_override: None,
            model_override: None,
            created_at: "2026-01-01T00:00:00.000Z",
        }
    }

    /// `COLUMNS` 必须覆盖 `turns` 的每一列：加迁移时忘改常量会在这里失败，
    /// 而不是在线上某个 `SELECT` 上以 `ColumnNotFound` 的形式暴露。
    #[tokio::test]
    async fn columns_match_schema() {
        let db = pool().await;
        let schema: Vec<(String,)> = sqlx::query_as("SELECT name FROM pragma_table_info('turns')")
            .fetch_all(&db)
            .await
            .unwrap();
        let mut expected: Vec<String> = schema.into_iter().map(|(name,)| name).collect();
        let mut listed: Vec<String> = COLUMNS
            .split(',')
            .map(|column| column.trim().to_string())
            .collect();
        expected.sort();
        listed.sort();
        assert_eq!(listed, expected);
    }

    #[tokio::test]
    async fn lifecycle_moves_through_every_state() {
        let db = pool().await;
        insert_queued(&db, new_turn("turn-1")).await.unwrap();

        let queued = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(queued.status, TurnStatus::Queued);
        assert_eq!(queued.started_at, None);
        assert_eq!(queued.origin, "interactive");
        assert_eq!(
            active_id(&db, "conv-1").await.unwrap().as_deref(),
            Some("turn-1")
        );
        assert_eq!(count_active_for_user(&db, "user-1").await.unwrap(), 1);
        assert_eq!(
            find_by_client_msg_id(&db, "conv-1", "turn-1")
                .await
                .unwrap()
                .unwrap()
                .id,
            "turn-1"
        );

        mark_running(&db, "turn-1").await.unwrap();
        assert_eq!(
            status_of(&db, "turn-1").await.unwrap(),
            Some(TurnStatus::Running)
        );
        assert!(
            get(&db, "turn-1")
                .await
                .unwrap()
                .unwrap()
                .started_at
                .is_some()
        );

        suspend(&db, "turn-1", r#"{"calls":[]}"#).await.unwrap();
        let waiting = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(waiting.status, TurnStatus::WaitingApproval);
        assert_eq!(
            waiting.pending_calls_json.as_deref(),
            Some(r#"{"calls":[]}"#)
        );

        // 只有 waiting_approval 能被 resume，重复调用第二次不应生效。
        assert_eq!(resume(&db, "turn-1").await.unwrap(), 1);
        assert_eq!(resume(&db, "turn-1").await.unwrap(), 0);
        assert_eq!(
            get(&db, "turn-1")
                .await
                .unwrap()
                .unwrap()
                .pending_calls_json,
            None
        );

        add_usage(&db, "turn-1", 10, 20, 30, 0.5).await.unwrap();
        let used = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(
            (used.input_tokens, used.output_tokens, used.total_tokens),
            (10, 20, 30)
        );
        assert_eq!(used.cost_usd, 0.5);
        assert_eq!(totals_for_user(&db, "user-1").await.unwrap(), (30, 0.5));
        assert_eq!(totals_all(&db).await.unwrap(), (30, 0.5));

        mark_completed(&db, "turn-1").await.unwrap();
        let done = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(done.status, TurnStatus::Completed);
        assert_eq!(done.error, None);
        assert!(done.finished_at.is_some());
        assert_eq!(active_id(&db, "conv-1").await.unwrap(), None);
        assert_eq!(count_active_for_user(&db, "user-1").await.unwrap(), 0);
        assert_eq!(count_for_user(&db, "user-1").await.unwrap(), 1);
    }

    #[tokio::test]
    async fn cancel_and_fail_keep_terminal_states() {
        let db = pool().await;
        insert_queued(&db, new_turn("turn-1")).await.unwrap();
        mark_running(&db, "turn-1").await.unwrap();

        // 后台路径：只动活跃 turn。
        let at = crate::db::now_iso();
        assert_eq!(cancel(&db, "turn-1", &at, true).await.unwrap(), 1);
        assert_eq!(cancel(&db, "turn-1", &at, true).await.unwrap(), 0);
        let cancelled = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(cancelled.status, TurnStatus::Cancelled);
        assert_eq!(cancelled.cancel_requested, 1);
        assert_eq!(cancel_requested(&db, "turn-1").await.unwrap(), Some(1));

        // 已落终态的 turn 不会被 fail_if_active 覆盖。
        assert_eq!(fail_if_active(&db, "turn-1", "boom").await.unwrap(), 0);
        assert_eq!(
            status_of(&db, "turn-1").await.unwrap(),
            Some(TurnStatus::Cancelled)
        );

        insert_queued(&db, new_turn("turn-2")).await.unwrap();
        mark_running(&db, "turn-2").await.unwrap();
        assert_eq!(fail_if_active(&db, "turn-2", "boom").await.unwrap(), 1);
        let failed = get(&db, "turn-2").await.unwrap().unwrap();
        assert_eq!(failed.status, TurnStatus::Failed);
        assert_eq!(failed.error.as_deref(), Some("boom"));
    }

    #[tokio::test]
    async fn recover_marks_unrecoverable_turns() {
        let db = pool().await;
        insert_queued(&db, new_turn("turn-1")).await.unwrap();
        assert_eq!(recover_interrupted(&db).await.unwrap(), 1);
        let recovered = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(recovered.status, TurnStatus::Interrupted);
        // 已有的 error 不被覆盖。
        assert_eq!(recovered.error.as_deref(), Some("server restarted"));
        // 已经没有可恢复的 turn，重复执行是幂等的。
        assert_eq!(recover_interrupted(&db).await.unwrap(), 0);
    }

    /// 窄列 / 单值查询没有结构体兜底，列名写错只会在运行期炸。对着一行真实
    /// 数据把每条读取都跑一遍，让 `prepare` 与解码阶段都过一遍。
    /// `ACTIVE` 是活跃集合在 SQL 里的字面量副本。它必须与 `TurnStatus::is_active`
    /// 一致，否则「一个会话一个活跃 turn」要么漏拦、要么误拦。
    #[test]
    fn active_sql_matches_the_enum() {
        let expected = TurnStatus::ALL
            .iter()
            .filter(|status| status.is_active())
            .map(|status| format!("'{}'", status.as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        assert_eq!(ACTIVE, format!("({expected})"));
    }

    #[tokio::test]
    async fn narrow_queries_decode_against_a_real_row() {
        let db = pool().await;
        insert_queued(&db, new_turn("turn-1")).await.unwrap();
        add_usage(&db, "turn-1", 3, 4, 7, 0.25).await.unwrap();

        assert_eq!(
            get_for_user(&db, "turn-1", "user-1")
                .await
                .unwrap()
                .unwrap()
                .id,
            "turn-1"
        );
        assert!(
            get_for_user(&db, "turn-1", "user-2")
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            get_many(&db, &["turn-1".to_string()]).await.unwrap().len(),
            1
        );
        assert_eq!(
            origin_of(&db, "turn-1").await.unwrap().as_deref(),
            Some("interactive")
        );
        assert_eq!(
            conversation_id_of(&db, "turn-1").await.unwrap().as_deref(),
            Some("conv-1")
        );
        assert_eq!(cancel_requested(&db, "turn-1").await.unwrap(), Some(0));
        assert_eq!(
            status_and_error_of(&db, "turn-1").await.unwrap(),
            Some((TurnStatus::Queued, None))
        );
        assert_eq!(
            execution_scope_of(&db, "turn-1").await.unwrap(),
            Some(("bot-1".to_string(), "conv-1".to_string(), None))
        );
        assert_eq!(tokens_since(&db, "user-1", "1970-01-01").await.unwrap(), 7);
        assert_eq!(tokens_since(&db, "user-1", "2999-01-01").await.unwrap(), 0);
    }

    #[tokio::test]
    async fn delete_queued_refuses_started_turns() {
        let db = pool().await;
        insert_queued(&db, new_turn("turn-1")).await.unwrap();
        mark_running(&db, "turn-1").await.unwrap();
        assert_eq!(delete_queued(&db, "turn-1").await.unwrap(), 0);
        assert_eq!(count_all(&db).await.unwrap(), 1);
        assert_eq!(count_running(&db).await.unwrap(), 1);
    }
}
