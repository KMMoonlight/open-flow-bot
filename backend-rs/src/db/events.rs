//! `events` 表的全部读写。
//!
//! `events` 是同步协议的水位来源：`id` 单调递增，客户端用 `since_seq` 拉增量。
//! 因此这里的所有查询都按 `id` 排序，且不提供跨用户读取的口子。
//!
//! 这一层只做 SQL 与行映射，不碰 JSON 序列化：`payload_json` 由调用方传入，
//! 这样错误类型保持在 `sqlx::Error` 一个维度上。

use sqlx::SqlitePool;

use super::models::EventCursor;
use crate::events::Event;

/// 重放用的列清单。
///
/// [`replay`] 按**位置**把结果映射进 tuple，所以这里的顺序必须与
/// [`replay`] 里的 tuple 类型逐项对应——换序不会报错，但会让广播出去的
/// 事件字段错位。
const EVENT_COLUMNS: &str =
    "id, user_id, bot_id, type, conversation_id, turn_id, message_seq, payload_json, created_at";

/// 一条待写入的事件。`payload_json` 由调用方序列化，避免在持久化层引入
/// 第二个错误类型。
pub struct NewEvent<'a> {
    pub user_id: &'a str,
    pub bot_id: &'a str,
    pub kind: &'a str,
    pub conversation_id: Option<&'a str>,
    pub turn_id: Option<&'a str>,
    pub message_seq: Option<i64>,
    pub payload_json: &'a str,
}

/// 事件所属的用户与 Bot。
///
/// 事件表存了冗余的 `user_id` / `bot_id` 以支持按用户过滤，两个 id 只能从会话
/// 或 turn 反查。`conversation_id` 优先：它比 `turn_id` 更具体，且未命中时直接
/// 回退到 `default`，不再尝试 `turn_id`（保持与历史行为一致）。
pub async fn owner_for(
    db: &SqlitePool,
    conversation_id: Option<&str>,
    turn_id: Option<&str>,
) -> Result<(String, String), sqlx::Error> {
    let found = if let Some(conversation_id) = conversation_id {
        sqlx::query_as::<_, (String, String)>(
            "SELECT user_id, bot_id FROM conversations WHERE id = ?",
        )
        .bind(conversation_id)
        .fetch_optional(db)
        .await?
    } else if let Some(turn_id) = turn_id {
        sqlx::query_as::<_, (String, String)>("SELECT user_id, bot_id FROM turns WHERE id = ?")
            .bind(turn_id)
            .fetch_optional(db)
            .await?
    } else {
        None
    };
    Ok(found.unwrap_or_else(|| ("default".into(), "default".into())))
}

/// 写入一条事件，返回 `(seq, created_at)`。
///
/// 两个返回值都来自本次写入：`seq` 是 `last_insert_rowid()`，`created_at` 是
/// 写入时取的时间戳，调用方据此组装 [`Event`]，保证返回给客户端的时间与库里
/// 存的完全一致。
pub async fn insert(db: &SqlitePool, new: NewEvent<'_>) -> Result<(i64, String), sqlx::Error> {
    let ts = crate::db::now_iso();
    let result = sqlx::query(
        "INSERT INTO events(user_id, bot_id, type, conversation_id, turn_id, message_seq, payload_json, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(new.user_id)
    .bind(new.bot_id)
    .bind(new.kind)
    .bind(new.conversation_id)
    .bind(new.turn_id)
    .bind(new.message_seq)
    .bind(new.payload_json)
    .bind(&ts)
    .execute(db)
    .await?;
    Ok((result.last_insert_rowid(), ts))
}

/// 用户当前的最大事件序号。WebSocket 握手用它告诉客户端服务端水位。
pub async fn max_seq(db: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM events WHERE user_id = ?")
        .bind(user_id)
        .fetch_one(db)
        .await
}

/// 水位之后还有多少条事件。握手用它判断重放是否被截断。
pub async fn count_after(
    db: &SqlitePool,
    user_id: &str,
    since_seq: i64,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE id > ? AND user_id = ?")
        .bind(since_seq)
        .bind(user_id)
        .fetch_one(db)
        .await
}

/// 重放水位之后的事件，按 `id` 升序，最多 `limit` 条。
///
/// `payload_json` 解析失败时降级为 `null`：一条坏事件不应该打断整个连接，
/// 客户端仍能靠 `seq` 推进水位。
pub async fn replay(
    db: &SqlitePool,
    user_id: &str,
    since_seq: i64,
    limit: i64,
) -> Result<Vec<Event>, sqlx::Error> {
    type Row = (
        i64,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<i64>,
        String,
        String,
    );
    let rows: Vec<Row> = sqlx::query_as(&format!(
        // 拼接的只有上面的编译期常量，没有外部输入。
        "SELECT {EVENT_COLUMNS} FROM events WHERE id > ? AND user_id = ? ORDER BY id ASC LIMIT ?"
    ))
    .bind(since_seq)
    .bind(user_id)
    .bind(limit)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                seq,
                user_id,
                bot_id,
                kind,
                conversation_id,
                turn_id,
                message_seq,
                payload_json,
                ts,
            )| Event {
                seq,
                user_id,
                bot_id,
                event: kind,
                conversation_id,
                turn_id,
                message_seq,
                payload: serde_json::from_str(&payload_json).unwrap_or(serde_json::Value::Null),
                ts,
            },
        )
        .collect())
}

/// 增量同步用的游标投影：只取三类引用，不读 `payload_json`。
pub(crate) async fn cursors(
    db: &SqlitePool,
    user_id: &str,
    since_seq: i64,
    limit: i64,
) -> Result<Vec<EventCursor>, sqlx::Error> {
    sqlx::query_as(
        "SELECT conversation_id, turn_id, message_seq FROM events WHERE id > ? AND user_id = ? ORDER BY id ASC LIMIT ?",
    )
    .bind(since_seq)
    .bind(user_id)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// 删除某个会话的全部事件。
///
/// 接受任意 executor，因为删除会话时它必须复用调用方的事务（`&mut *tx`）。
pub async fn delete_for_conversation<'e, E>(
    executor: E,
    conversation_id: &str,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("DELETE FROM events WHERE conversation_id = ?")
        .bind(conversation_id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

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

    /// 写一条事件并返回 `(seq, ts)`，payload 由调用方给 JSON 文本。
    async fn write(
        db: &SqlitePool,
        user_id: &str,
        bot_id: &str,
        kind: &str,
        conversation_id: Option<&str>,
        message_seq: Option<i64>,
        payload_json: &str,
    ) -> (i64, String) {
        insert(
            db,
            NewEvent {
                user_id,
                bot_id,
                kind,
                conversation_id,
                turn_id: None,
                message_seq,
                payload_json,
            },
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn replay_maps_every_column_to_the_right_field() {
        let db = pool().await;
        let (first_seq, first_ts) = write(
            &db,
            "user-1",
            "bot-1",
            "turn.started",
            Some("conv-1"),
            Some(3),
            r#"{"a":1}"#,
        )
        .await;
        let (second_seq, _) =
            write(&db, "user-1", "bot-1", "turn.completed", None, None, "{}").await;
        // 另一个用户的事件必须被过滤掉，否则会串号广播。
        write(&db, "user-2", "bot-9", "turn.started", None, None, "{}").await;

        assert!(second_seq > first_seq);
        assert_eq!(max_seq(&db, "user-1").await.unwrap(), second_seq);
        assert_eq!(count_after(&db, "user-1", first_seq).await.unwrap(), 1);

        let replayed = replay(&db, "user-1", 0, 10).await.unwrap();
        assert_eq!(replayed.len(), 2);

        // 逐字段断言：replay 按列位置构造 Event，列序错位不会有编译错误。
        let first = &replayed[0];
        assert_eq!(first.seq, first_seq);
        assert_eq!(first.user_id, "user-1");
        assert_eq!(first.bot_id, "bot-1");
        assert_eq!(first.event, "turn.started");
        assert_eq!(first.conversation_id.as_deref(), Some("conv-1"));
        assert_eq!(first.turn_id, None);
        assert_eq!(first.message_seq, Some(3));
        assert_eq!(first.payload, json!({"a": 1}));
        assert_eq!(first.ts, first_ts);
        assert_eq!(replayed[1].seq, second_seq);
        assert_eq!(replayed[1].event, "turn.completed");

        // limit 生效；游标从水位继续。
        assert_eq!(replay(&db, "user-1", 0, 1).await.unwrap().len(), 1);
        let page = replay(&db, "user-1", first_seq, 10).await.unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].seq, second_seq);
    }

    #[tokio::test]
    async fn replay_degrades_a_broken_payload_to_null() {
        let db = pool().await;
        write(&db, "user-1", "bot-1", "weird", None, None, "not json").await;
        let replayed = replay(&db, "user-1", 0, 10).await.unwrap();
        assert_eq!(replayed[0].payload, Value::Null);
    }

    #[tokio::test]
    async fn owner_prefers_conversation_and_never_falls_back_to_turn() {
        let db = pool().await;
        // 故意让 turn 的归属与 conversation 不同，才能分辨优先级。
        sqlx::query(
            "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, origin, created_at) VALUES('turn-1', 'conv-1', 'user-2', 'bot-2', 'queued', 'interactive', 'now')",
        )
        .execute(&db)
        .await
        .unwrap();

        assert_eq!(
            owner_for(&db, Some("conv-1"), Some("turn-1"))
                .await
                .unwrap(),
            ("user-1".to_string(), "bot-1".to_string())
        );
        assert_eq!(
            owner_for(&db, None, Some("turn-1")).await.unwrap(),
            ("user-2".to_string(), "bot-2".to_string())
        );
        // conversation 未命中时不回落到 turn，直接 default。
        assert_eq!(
            owner_for(&db, Some("missing"), Some("turn-1"))
                .await
                .unwrap(),
            ("default".to_string(), "default".to_string())
        );
        assert_eq!(
            owner_for(&db, None, None).await.unwrap(),
            ("default".to_string(), "default".to_string())
        );
    }

    #[tokio::test]
    async fn cursors_project_only_references() {
        let db = pool().await;
        write(
            &db,
            "user-1",
            "bot-1",
            "message.created",
            Some("conv-1"),
            Some(7),
            &json!({"payload": "x".repeat(4096)}).to_string(),
        )
        .await;

        let cursors = cursors(&db, "user-1", 0, 10).await.unwrap();
        assert_eq!(cursors.len(), 1);
        assert_eq!(cursors[0].conversation_id.as_deref(), Some("conv-1"));
        assert_eq!(cursors[0].turn_id, None);
        assert_eq!(cursors[0].message_seq, Some(7));
    }

    #[tokio::test]
    async fn delete_for_conversation_only_touches_that_conversation() {
        let db = pool().await;
        sqlx::query(
            "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES('conv-2', 'user-1', 'bot-1', 'other', 'now', 'now')",
        )
        .execute(&db)
        .await
        .unwrap();
        write(&db, "user-1", "bot-1", "a", Some("conv-1"), None, "{}").await;
        write(&db, "user-1", "bot-1", "b", Some("conv-2"), None, "{}").await;

        // 与调用方一致：删除发生在调用方的事务里，提交后才生效。这里不读中间
        // 状态——池只有一条连接（内存库要求），事务未提交时读会等锁。
        let mut tx = db.begin().await.unwrap();
        let removed = delete_for_conversation(&mut *tx, "conv-1").await.unwrap();
        tx.commit().await.unwrap();

        assert_eq!(removed, 1);
        let remaining = replay(&db, "user-1", 0, 10).await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].conversation_id.as_deref(), Some("conv-2"));
    }
}
