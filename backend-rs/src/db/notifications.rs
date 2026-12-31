use sqlx::SqlitePool;

use crate::db::now_iso;
use crate::services::notifications::NotificationRow;

pub(super) const ANSWER_SEQ: &str = "(SELECT m.seq FROM messages m
    JOIN turns t0 ON t0.id=m.turn_id AND t0.conversation_id=m.conversation_id
    WHERE t0.user_id=n.user_id AND m.turn_id=json_extract(n.data_json,'$.turn_id')
      AND m.conversation_id=json_extract(n.data_json,'$.conversation_id')
      AND m.role='assistant' AND m.draft_content IS NULL
      AND coalesce(m.tool_calls_json,'[]') IN ('[]','null','')
    ORDER BY m.seq DESC LIMIT 1)";

const SUBJECT: &str = "json((SELECT json_object('title',substr(c.title,1,96),
    'request',CASE WHEN t.origin='interactive' THEN
      (SELECT trim(substr(m.content,1,instr(substr(m.content,1,80)||char(10),char(10))-1))
       FROM messages m WHERE m.turn_id=t.id AND m.conversation_id=c.id
         AND m.role='user' AND m.draft_content IS NULL ORDER BY m.seq LIMIT 1) END)
    FROM turns t JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id
    WHERE t.user_id=n.user_id AND t.id=json_extract(n.data_json,'$.turn_id')
      AND c.id=json_extract(n.data_json,'$.conversation_id')))";

pub async fn get(
    db: &SqlitePool,
    user_id: &str,
    id: &str,
) -> Result<Option<NotificationRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM notifications WHERE id = ? AND user_id = ?",
        crate::db::models::NOTIFICATION_COLUMNS
    ))
    .bind(id)
    .bind(user_id)
    .fetch_optional(db)
    .await
}

pub async fn list(
    db: &SqlitePool,
    user_id: &str,
    unread_only: bool,
    bot_id: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<NotificationRow>, sqlx::Error> {
    let mut sql = format!(
        "SELECT n.id,n.user_id,n.bot_id,n.type,n.title,n.body,n.read_at,n.created_at,
         CASE WHEN NOT json_valid(n.data_json) THEN n.data_json
              WHEN n.type='approval.requested' THEN json_set(n.data_json,
                '$.subject',{SUBJECT},
                '$.approval_status',COALESCE((SELECT a.status FROM approval_history a
                   WHERE a.user_id=n.user_id AND a.id=json_extract(n.data_json,'$.approval_id')),'closed'),
                '$.question',EXISTS(SELECT 1 FROM approval_history a WHERE a.user_id=n.user_id
                    AND a.id=json_extract(n.data_json,'$.approval_id') AND a.tool_name='ask_user'))
              WHEN n.type='turn.completed' THEN json_set(n.data_json,'$.review_status',
                (SELECT CASE WHEN r.decision IS NOT NULL THEN r.decision
                       WHEN s.withdrawn_at IS NOT NULL THEN 'withdrawn'
                       WHEN p.turn_id IS NOT NULL THEN 'pending' END
                 FROM signoff_requests s JOIN turn_reviews r ON r.turn_id=s.turn_id
                 LEFT JOIN pending_signoffs p ON p.turn_id=s.turn_id
                 WHERE s.reviewer_id=n.user_id AND s.turn_id=json_extract(n.data_json,'$.turn_id')),
                 '$.message_seq',{ANSWER_SEQ},'$.subject',{SUBJECT})
              WHEN n.type='turn.failed' THEN json_set(n.data_json,'$.subject',{SUBJECT})
              ELSE n.data_json END AS data_json
         FROM notifications n WHERE n.user_id=?",
    );
    if unread_only {
        sql.push_str(" AND read_at IS NULL");
    }
    if bot_id.is_some() {
        sql.push_str(" AND bot_id = ?");
    }
    sql.push_str(" ORDER BY created_at DESC LIMIT ? OFFSET ?");
    let mut request = sqlx::query_as::<_, NotificationRow>(&sql).bind(user_id);
    if let Some(bot_id) = bot_id {
        request = request.bind(bot_id);
    }
    request.bind(limit).bind(offset).fetch_all(db).await
}

pub async fn unread_count(db: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM notifications WHERE user_id = ? AND read_at IS NULL")
        .bind(user_id)
        .fetch_one(db)
        .await
}

pub async fn mark_read(db: &SqlitePool, user_id: &str, id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE notifications SET read_at = ? WHERE id = ? AND user_id = ? AND read_at IS NULL",
    )
    .bind(now_iso())
    .bind(id)
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn mark_all_read(db: &SqlitePool, user_id: &str) -> Result<u64, sqlx::Error> {
    let result =
        sqlx::query("UPDATE notifications SET read_at = ? WHERE user_id = ? AND read_at IS NULL")
            .bind(now_iso())
            .bind(user_id)
            .execute(db)
            .await?;
    Ok(result.rows_affected())
}

pub async fn mark_unread(db: &SqlitePool, user_id: &str, id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE notifications SET read_at = NULL WHERE id = ? AND user_id = ? AND read_at IS NOT NULL",
    )
    .bind(id)
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn delete(db: &SqlitePool, user_id: &str, id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM notifications WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}
pub struct NotificationWrite<'a> {
    pub id: &'a str,
    pub user_id: &'a str,
    pub bot_id: Option<&'a str>,
    pub kind: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub data_json: &'a str,
    pub created_at: &'a str,
}

pub async fn create<'e>(
    pool: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    write: NotificationWrite<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO notifications(id, user_id, bot_id, type, title, body, data_json, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(write.id)
    .bind(write.user_id)
    .bind(write.bot_id)
    .bind(write.kind)
    .bind(write.title)
    .bind(write.body)
    .bind(write.data_json)
    .bind(write.created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn count_since(
    pool: &SqlitePool,
    user_id: &str,
    since: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM notifications WHERE user_id = ? AND created_at >= ?")
        .bind(user_id)
        .bind(since)
        .fetch_one(pool)
        .await
}
