//! `messages` 表的全部读写。
//!
//! 消息有两种存在形态：
//!
//! * **草稿**：`draft_content IS NOT NULL`，流式生成中，`content` 为空串。
//!   客户端只用它渲染"正在写"，断线后以落库内容为准。
//! * **落库**：`draft_content IS NULL`，`content` 是最终文本。
//!
//! 因此所有"真正读历史"的查询都必须带 `draft_content IS NULL`，否则会把半截
//! 回答喂回模型。本模块把这批查询固定成 `final_*` / `*_slice` 系列函数。
//!
//! `messages` 表被 0001 / 0027 两个迁移改过，[`COLUMNS`] 需与
//! `PRAGMA table_info(messages)` 一致，`columns_match_schema` 测试会拦住漏列。

use sqlx::SqlitePool;

use super::models::{MessageRow, MessageSlice};

/// `SELECT *` 的显式替代，顺序与 [`MessageRow`] 一致。
pub const COLUMNS: &str = "seq, id, conversation_id, turn_id, role, content, draft_content, \
    tool_calls_json, tool_call_id, reasoning_json, created_at";

/// 新建一条落库消息需要的字段。
pub struct NewMessage<'a> {
    pub id: &'a str,
    pub conversation_id: &'a str,
    pub turn_id: Option<&'a str>,
    pub role: &'a str,
    pub content: &'a str,
    pub tool_calls_json: Option<&'a str>,
    pub tool_call_id: Option<&'a str>,
    pub reasoning_json: Option<&'a str>,
    /// 写入 `created_at` 的时间戳。调用方通常还要把同一时间戳写进会话的
    /// `updated_at` 与事件，必须完全一致。
    pub created_at: &'a str,
}

// ---------------------------------------------------------------- 读取

/// 批量按 seq 取消息（增量同步用）。空输入直接返回空，避免拼出 `IN ()`。
pub async fn get_many(db: &SqlitePool, seqs: &[i64]) -> Result<Vec<MessageRow>, sqlx::Error> {
    if seqs.is_empty() {
        return Ok(vec![]);
    }
    let placeholders = vec!["?"; seqs.len()].join(",");
    let sql =
        format!("SELECT {COLUMNS} FROM messages WHERE seq IN ({placeholders}) ORDER BY seq ASC");
    let mut request = sqlx::query_as::<_, MessageRow>(&sql);
    for seq in seqs {
        request = request.bind(seq);
    }
    request.fetch_all(db).await
}

/// 历史向前翻页（`seq < before_seq`，按 seq 倒序）。
pub async fn page_before(
    db: &SqlitePool,
    conversation_id: &str,
    before_seq: i64,
    limit: i64,
) -> Result<Vec<MessageRow>, sqlx::Error> {
    let sql = format!(
        "SELECT {COLUMNS} FROM messages WHERE conversation_id = ? AND seq < ? ORDER BY seq DESC LIMIT ?"
    );
    sqlx::query_as(&sql)
        .bind(conversation_id)
        .bind(before_seq)
        .bind(limit)
        .fetch_all(db)
        .await
}

/// 水位之后的新消息（按 seq 升序）。
pub async fn page_after(
    db: &SqlitePool,
    conversation_id: &str,
    after_seq: i64,
    limit: i64,
) -> Result<Vec<MessageRow>, sqlx::Error> {
    let sql = format!(
        "SELECT {COLUMNS} FROM messages WHERE conversation_id = ? AND seq > ? ORDER BY seq ASC LIMIT ?"
    );
    sqlx::query_as(&sql)
        .bind(conversation_id)
        .bind(after_seq)
        .bind(limit)
        .fetch_all(db)
        .await
}

pub async fn count_before(
    db: &SqlitePool,
    conversation_id: &str,
    before_seq: i64,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE conversation_id = ? AND seq < ?")
        .bind(conversation_id)
        .bind(before_seq)
        .fetch_one(db)
        .await
}

pub async fn count_after(
    db: &SqlitePool,
    conversation_id: &str,
    after_seq: i64,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE conversation_id = ? AND seq > ?")
        .bind(conversation_id)
        .bind(after_seq)
        .fetch_one(db)
        .await
}

/// 会话的全部落库消息（导出用，按 seq 升序）。
pub async fn final_messages(
    db: &SqlitePool,
    conversation_id: &str,
) -> Result<Vec<MessageRow>, sqlx::Error> {
    let sql = format!(
        "SELECT {COLUMNS} FROM messages WHERE conversation_id = ? AND draft_content IS NULL ORDER BY seq ASC"
    );
    sqlx::query_as(&sql)
        .bind(conversation_id)
        .fetch_all(db)
        .await
}

/// 截止某个 seq 的落库消息（压缩摘要之前的快照用）。
pub async fn final_messages_through<'e, E>(
    executor: E,
    conversation_id: &str,
    through_seq: i64,
) -> Result<Vec<MessageRow>, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let sql = format!(
        "SELECT {COLUMNS} FROM messages WHERE conversation_id = ? AND seq <= ? AND draft_content IS NULL ORDER BY seq ASC"
    );
    sqlx::query_as(&sql)
        .bind(conversation_id)
        .bind(through_seq)
        .fetch_all(executor)
        .await
}

/// 会话当前最大 seq（重新生成回答后回写事件的游标用）。
pub async fn max_seq(db: &SqlitePool, conversation_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COALESCE(MAX(seq), 0) FROM messages WHERE conversation_id = ?")
        .bind(conversation_id)
        .fetch_one(db)
        .await
}

pub async fn count_for_user(db: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM messages WHERE conversation_id IN (SELECT id FROM conversations WHERE user_id = ?)",
    )
    .bind(user_id)
    .fetch_one(db)
    .await
}

pub async fn count_all(db: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM messages")
        .fetch_one(db)
        .await
}

/// 历史回放用的窄列投影（不读 draft 与附件）。
pub(crate) async fn history_slice(
    db: &SqlitePool,
    conversation_id: &str,
    through_seq: i64,
    limit: i64,
) -> Result<Vec<MessageSlice>, sqlx::Error> {
    sqlx::query_as(
        "SELECT seq, role, content, tool_calls_json, tool_call_id, reasoning_json FROM messages WHERE conversation_id = ? AND seq > ? AND draft_content IS NULL ORDER BY seq DESC LIMIT ?",
    )
    .bind(conversation_id)
    .bind(through_seq)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// 落库消息的 `(seq, role, content)`，按 seq 升序（压缩与工具结果回填用）。
pub async fn slices_after(
    db: &SqlitePool,
    conversation_id: &str,
    after_seq: i64,
) -> Result<Vec<(i64, String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT seq, role, content FROM messages WHERE conversation_id = ? AND draft_content IS NULL AND seq > ? ORDER BY seq ASC",
    )
    .bind(conversation_id)
    .bind(after_seq)
    .fetch_all(db)
    .await
}

/// 最近的 `limit` 条落库消息的 `(role, content)`，**倒序**返回。
pub async fn recent_pairs(
    db: &SqlitePool,
    conversation_id: &str,
    limit: i64,
) -> Result<Vec<(String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT role, content FROM messages WHERE conversation_id = ? AND draft_content IS NULL ORDER BY seq DESC LIMIT ?",
    )
    .bind(conversation_id)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// 会话里最终落库的用户消息条数（判断是否首轮）。
pub async fn count_user_messages(
    db: &SqlitePool,
    conversation_id: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM messages WHERE conversation_id = ? AND role = 'user' AND draft_content IS NULL",
    )
    .bind(conversation_id)
    .fetch_one(db)
    .await
}

/// 最近一条落库用户消息的正文。自动命名会话与上下文引用都用它。
pub async fn last_user_content(
    db: &SqlitePool,
    conversation_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'user' AND draft_content IS NULL ORDER BY seq DESC LIMIT 1",
    )
    .bind(conversation_id)
    .fetch_optional(db)
    .await
}

/// 会话里最近一条 assistant 正文。
///
/// 注意：**不过滤草稿**（与历史行为一致）。流式生成中调用会读到半截内容，
/// 调用方都是"本轮已结束"的路径（导出、任务回填），因此可以接受。
pub async fn last_assistant_content(
    db: &SqlitePool,
    conversation_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'assistant' ORDER BY seq DESC LIMIT 1",
    )
    .bind(conversation_id)
    .fetch_optional(db)
    .await
}

/// 一轮里最近一条 assistant 正文（OpenAI 兼容入口回填结果用）。
///
/// 同样**不过滤草稿**：调用点都在 turn 落终态之后。
pub async fn last_assistant_content_for_turn(
    db: &SqlitePool,
    turn_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT content FROM messages WHERE turn_id = ? AND role = 'assistant' ORDER BY seq DESC LIMIT 1",
    )
    .bind(turn_id)
    .fetch_optional(db)
    .await
}

/// 一轮里最近一条落库 assistant 消息的 seq。
pub async fn last_assistant_seq_for_turn(
    db: &SqlitePool,
    turn_id: &str,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT seq FROM messages WHERE turn_id = ? AND role = 'assistant' ORDER BY seq DESC LIMIT 1",
    )
    .bind(turn_id)
    .fetch_optional(db)
    .await
}

/// 一轮里最近一条落库 assistant 消息的 reasoning 原文。
pub async fn last_assistant_reasoning_for_turn(
    db: &SqlitePool,
    turn_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT reasoning_json FROM messages WHERE turn_id = ? AND role = 'assistant' ORDER BY seq DESC LIMIT 1",
    )
    .bind(turn_id)
    .fetch_optional(db)
    .await
}

/// 按 seq 取单条消息的 `(role, turn_id)`，并校验会话归属。
pub async fn find_for_user(
    db: &SqlitePool,
    seq: i64,
    conversation_id: &str,
    user_id: &str,
) -> Result<Option<(String, Option<String>)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT role, turn_id FROM messages WHERE seq = ? AND conversation_id = ? AND conversation_id IN (SELECT id FROM conversations WHERE user_id = ?)",
    )
    .bind(seq)
    .bind(conversation_id)
    .bind(user_id)
    .fetch_optional(db)
    .await
}

// ---------------------------------------------------------------- 写入
//
// 与 `db::turns` 一致：写入函数接受任意 executor，既能接 `&SqlitePool` 也能接
// 调用方事务里的 `&mut *tx`。

/// 插入一条落库消息，返回 seq。
pub async fn insert<'e, E>(executor: E, message: NewMessage<'_>) -> Result<i64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "INSERT INTO messages(id, conversation_id, turn_id, role, content, draft_content, tool_calls_json, tool_call_id, reasoning_json, created_at) VALUES(?, ?, ?, ?, ?, NULL, ?, ?, ?, ?)",
    )
    .bind(message.id)
    .bind(message.conversation_id)
    .bind(message.turn_id)
    .bind(message.role)
    .bind(message.content)
    .bind(message.tool_calls_json)
    .bind(message.tool_call_id)
    .bind(message.reasoning_json)
    .bind(message.created_at)
    .execute(executor)
    .await?;
    Ok(result.last_insert_rowid())
}

/// 开一条 assistant 草稿：`content` 与 `draft_content` 都是空串，靠
/// `draft_content IS NOT NULL` 与落库消息区分。
pub async fn begin_draft<'e, E>(
    executor: E,
    id: &str,
    conversation_id: &str,
    turn_id: &str,
    created_at: &str,
) -> Result<i64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "INSERT INTO messages(id, conversation_id, turn_id, role, content, draft_content, created_at) VALUES(?, ?, ?, 'assistant', '', '', ?)",
    )
    .bind(id)
    .bind(conversation_id)
    .bind(turn_id)
    .bind(created_at)
    .execute(executor)
    .await?;
    Ok(result.last_insert_rowid())
}

/// 追加流式增量。只对草稿生效，避免把已落库消息改回草稿态。
pub async fn update_draft<'e, E>(executor: E, seq: i64, text: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE messages SET draft_content = ? WHERE seq = ? AND draft_content IS NOT NULL",
    )
    .bind(text)
    .bind(seq)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

/// 草稿转正：写最终正文、清空 `draft_content`。
pub async fn finish_draft<'e, E>(
    executor: E,
    seq: i64,
    content: &str,
    tool_calls_json: Option<&str>,
    reasoning_json: Option<&str>,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE messages SET content = ?, draft_content = NULL, tool_calls_json = ?, reasoning_json = ? WHERE seq = ?",
    )
    .bind(content)
    .bind(tool_calls_json)
    .bind(reasoning_json)
    .bind(seq)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn delete<'e, E>(executor: E, seq: i64) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("DELETE FROM messages WHERE seq = ?")
        .bind(seq)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

/// 按会话归属删除单条消息。
pub async fn delete_one<'e, E>(
    executor: E,
    seq: i64,
    conversation_id: &str,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("DELETE FROM messages WHERE seq = ? AND conversation_id = ?")
        .bind(seq)
        .bind(conversation_id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

/// 删除一轮的所有消息（调度器回收未能启动的 turn 时用）。
pub async fn delete_for_turn<'e, E>(executor: E, turn_id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("DELETE FROM messages WHERE turn_id = ?")
        .bind(turn_id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

/// 删除某个 seq 起的所有消息（重新生成回答）。
pub async fn delete_from_seq<'e, E>(
    executor: E,
    conversation_id: &str,
    from_seq: i64,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("DELETE FROM messages WHERE conversation_id = ? AND seq >= ?")
        .bind(conversation_id)
        .bind(from_seq)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

/// 分支复制时把源消息的附件挂到新消息上。
pub async fn copy_attachments(
    conn: &mut sqlx::SqliteConnection,
    from_seq: i64,
    to_seq: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT OR IGNORE INTO message_attachments(message_seq, file_id) \
         SELECT ?, file_id FROM message_attachments WHERE message_seq = ?",
    )
    .bind(to_seq)
    .bind(from_seq)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// 删除单条消息的附件关联。
pub async fn delete_attachments(
    conn: &mut sqlx::SqliteConnection,
    seq: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM message_attachments WHERE message_seq = ?")
        .bind(seq)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// 删除某会话从 `seq` 起所有消息的附件关联（重新生成、截断）。
pub async fn delete_attachments_from(
    conn: &mut sqlx::SqliteConnection,
    conversation_id: &str,
    seq: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM message_attachments \
         WHERE message_seq IN (SELECT seq FROM messages WHERE conversation_id = ? AND seq >= ?)",
    )
    .bind(conversation_id)
    .bind(seq)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// 按消息序号批量取附件（`seqs` 会分块，避免超出 SQLite 的参数上限）。
pub async fn attachments_for(
    pool: &SqlitePool,
    seqs: &[i64],
) -> Result<Vec<super::models::MessageAttachmentRow>, sqlx::Error> {
    let mut rows = Vec::new();
    for chunk in seqs.chunks(400) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT ma.message_seq, f.id AS file_id, f.name, f.mime, f.size, f.sha256 \
             FROM message_attachments ma JOIN files f ON f.id = ma.file_id \
             WHERE ma.message_seq IN ({placeholders})"
        );
        let mut request = sqlx::query_as::<_, super::models::MessageAttachmentRow>(&sql);
        for seq in chunk {
            request = request.bind(seq);
        }
        rows.extend(request.fetch_all(pool).await?);
    }
    Ok(rows)
}

/// 把文件挂到某条消息上（重复挂载忽略）。
pub async fn attach_file(pool: &SqlitePool, seq: i64, file_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT OR IGNORE INTO message_attachments(message_seq, file_id) VALUES(?, ?)")
        .bind(seq)
        .bind(file_id)
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    async fn insert_user_message(db: &SqlitePool, turn_id: Option<&str>, content: &str) -> i64 {
        // `messages.id` 有唯一约束，测试里每条消息用独立 id。
        let id = uuid::Uuid::new_v4().simple().to_string();
        insert(
            db,
            NewMessage {
                id: &id,
                conversation_id: "conv-1",
                turn_id,
                role: "user",
                content,
                tool_calls_json: None,
                tool_call_id: None,
                reasoning_json: None,
                created_at: "2026-01-01T00:00:00.000Z",
            },
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn columns_match_schema() {
        let db = pool().await;
        let schema: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_table_info('messages')")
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
    async fn draft_only_becomes_history_once_finished() {
        let db = pool().await;
        let user_seq = insert_user_message(&db, Some("turn-1"), "hello").await;
        let draft_seq = begin_draft(&db, "m2", "conv-1", "turn-1", "2026-01-01T00:00:00.000Z")
            .await
            .unwrap();
        assert!(draft_seq > user_seq);

        // 草稿不进入历史：模型不会读到半截回答。
        assert_eq!(final_messages(&db, "conv-1").await.unwrap().len(), 1);
        assert_eq!(history_slice(&db, "conv-1", 0, 10).await.unwrap().len(), 1);
        assert_eq!(count_user_messages(&db, "conv-1").await.unwrap(), 1);

        update_draft(&db, draft_seq, "partial").await.unwrap();
        let rows = page_after(&db, "conv-1", 0, 10).await.unwrap();
        assert_eq!(rows[1].draft_content.as_deref(), Some("partial"));
        assert_eq!(rows[1].content, "");

        finish_draft(&db, draft_seq, "final answer", None, Some(r#"["r"]"#))
            .await
            .unwrap();
        let finished = page_after(&db, "conv-1", 0, 10).await.unwrap();
        assert_eq!(finished[1].draft_content, None);
        assert_eq!(finished[1].content, "final answer");
        assert_eq!(finished[1].reasoning_json.as_deref(), Some(r#"["r"]"#));
        assert_eq!(final_messages(&db, "conv-1").await.unwrap().len(), 2);
        assert_eq!(max_seq(&db, "conv-1").await.unwrap(), draft_seq);
        assert_eq!(
            last_assistant_content(&db, "conv-1")
                .await
                .unwrap()
                .as_deref(),
            Some("final answer")
        );
        assert_eq!(
            last_assistant_content_for_turn(&db, "turn-1")
                .await
                .unwrap()
                .as_deref(),
            Some("final answer")
        );
        assert_eq!(
            last_assistant_seq_for_turn(&db, "turn-1").await.unwrap(),
            Some(draft_seq)
        );
        assert_eq!(
            last_assistant_reasoning_for_turn(&db, "turn-1")
                .await
                .unwrap()
                .as_deref(),
            Some(r#"["r"]"#)
        );
    }

    #[tokio::test]
    async fn paging_and_counts_track_the_seq_window() {
        let db = pool().await;
        for _ in 0..5 {
            insert_user_message(&db, None, "m").await;
        }
        let all = page_after(&db, "conv-1", 0, 100).await.unwrap();
        assert_eq!(all.len(), 5);
        let target = all[2].seq;

        let before = page_before(&db, "conv-1", target, 100).await.unwrap();
        assert_eq!(before.len(), 2);
        assert!(before[0].seq > before[1].seq, "向前翻页按 seq 倒序");
        assert_eq!(count_before(&db, "conv-1", target).await.unwrap(), 2);
        assert_eq!(count_after(&db, "conv-1", target).await.unwrap(), 2);

        let pairs = recent_pairs(&db, "conv-1", 2).await.unwrap();
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].0, "user");

        let batch = get_many(&db, &[all[0].seq, all[3].seq]).await.unwrap();
        assert_eq!(batch.len(), 2);
        assert!(batch[0].seq < batch[1].seq);
        assert!(get_many(&db, &[]).await.unwrap().is_empty());
        assert_eq!(count_all(&db).await.unwrap(), 5);
        assert_eq!(count_for_user(&db, "user-1").await.unwrap(), 5);
        assert_eq!(count_for_user(&db, "user-2").await.unwrap(), 0);
    }

    /// 窄列查询（手写 `SELECT`）没有 `FROM` 结构体兜底，列名写错只会在运行期
    /// 炸。这里对着一行真实数据把每条窄查询都跑一遍：`prepare` 阶段就会报
    /// `no such column`，解码阶段会报类型不符。
    #[tokio::test]
    async fn narrow_queries_decode_against_a_real_row() {
        let db = pool().await;
        let user_seq = insert_user_message(&db, Some("turn-1"), "hello").await;
        let assistant_seq = insert(
            &db,
            NewMessage {
                id: "assistant-1",
                conversation_id: "conv-1",
                turn_id: Some("turn-1"),
                role: "assistant",
                content: "hi there",
                tool_calls_json: Some("[]"),
                tool_call_id: None,
                reasoning_json: Some("[]"),
                created_at: "2026-01-01T00:00:00.000Z",
            },
        )
        .await
        .unwrap();

        // history_slice 按 seq 倒序返回（最近的在前面），调用方负责 reverse。
        let slice = history_slice(&db, "conv-1", 0, 10).await.unwrap();
        assert_eq!(slice.len(), 2);
        assert_eq!(slice[0].seq, assistant_seq);
        assert_eq!(slice[0].content, "hi there");
        assert_eq!(slice[1].seq, user_seq);
        assert_eq!(slice[1].content, "hello");

        let rows = slices_after(&db, "conv-1", 0).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[1],
            (assistant_seq, "assistant".into(), "hi there".into())
        );

        let pairs = recent_pairs(&db, "conv-1", 10).await.unwrap();
        assert_eq!(pairs[0], ("assistant".into(), "hi there".into()));

        assert_eq!(
            find_for_user(&db, user_seq, "conv-1", "user-1")
                .await
                .unwrap(),
            Some(("user".into(), Some("turn-1".into())))
        );
        assert_eq!(
            last_user_content(&db, "conv-1").await.unwrap().as_deref(),
            Some("hello")
        );
        assert_eq!(
            last_assistant_reasoning_for_turn(&db, "turn-1")
                .await
                .unwrap()
                .as_deref(),
            Some("[]")
        );
        assert_eq!(max_seq(&db, "conv-1").await.unwrap(), assistant_seq);
    }

    #[tokio::test]
    async fn deletes_respect_ownership_and_ranges() {
        let db = pool().await;
        for _ in 0..3 {
            insert_user_message(&db, Some("turn-1"), "m").await;
        }
        let rows = page_after(&db, "conv-1", 0, 10).await.unwrap();

        // 会话不匹配时删不掉。
        assert_eq!(delete_one(&db, rows[0].seq, "conv-other").await.unwrap(), 0);
        assert_eq!(
            find_for_user(&db, rows[0].seq, "conv-1", "user-2")
                .await
                .unwrap(),
            None
        );
        assert!(
            find_for_user(&db, rows[0].seq, "conv-1", "user-1")
                .await
                .unwrap()
                .is_some()
        );

        assert_eq!(
            delete_from_seq(&db, "conv-1", rows[1].seq).await.unwrap(),
            2
        );
        assert_eq!(count_all(&db).await.unwrap(), 1);
        assert_eq!(delete_for_turn(&db, "turn-1").await.unwrap(), 1);
        assert_eq!(count_all(&db).await.unwrap(), 0);
    }
}
