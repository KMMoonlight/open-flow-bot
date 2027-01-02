use super::{notifications::CLOSED_ALERT, now_iso};
use sqlx::SqlitePool;

#[derive(sqlx::FromRow, serde::Serialize, ts_rs::TS)]
pub struct ActivityItem {
    pub id: String,
    pub conversation: Option<String>,
    pub turn: Option<String>,
    #[ts(type = "number | null")]
    pub message_seq: Option<i64>,
    pub approval: Option<String>,
    pub kind: String,
    pub created_at: String,
    pub pending_request: Option<String>,
}

fn columns() -> String {
    let answer = super::notifications::ANSWER_SEQ;
    format!("SELECT n.id,n.type AS kind,n.created_at,c.id AS conversation,t.id AS turn,a.id AS approval,
 CASE WHEN n.type='approval.requested' AND a.status='pending'
 THEN CASE WHEN a.tool_name='ask_user' THEN 'question' ELSE 'approval' END END AS pending_request,
 CASE WHEN n.type='turn.completed' AND t.id IS NOT NULL AND json_valid(n.data_json)
 THEN {answer} END AS message_seq
 FROM notifications n
 LEFT JOIN conversations c ON c.user_id=n.user_id AND c.id=CASE WHEN json_valid(n.data_json) THEN json_extract(n.data_json,'$.conversation_id') END
 LEFT JOIN turns t ON t.user_id=n.user_id AND t.conversation_id=c.id AND t.id=CASE WHEN json_valid(n.data_json) THEN json_extract(n.data_json,'$.turn_id') END
 LEFT JOIN approval_history a ON a.user_id=n.user_id AND a.turn_id=t.id AND a.id=CASE WHEN json_valid(n.data_json) THEN json_extract(n.data_json,'$.approval_id') END")
}

pub async fn unread(
    pool: &SqlitePool,
    user: &str,
    viewing: &[String],
) -> Result<Vec<ActivityItem>, sqlx::Error> {
    let priority = if viewing.is_empty() {
        ""
    } else {
        "CASE WHEN t.id IN (SELECT value FROM json_each(?2)) THEN 0
              WHEN n.type='subagent.completed' AND c.id IN (SELECT value FROM json_each(?2)) THEN 0
              ELSE 1 END,"
    };
    let sql = format!(
        "{} WHERE n.user_id=?1 AND n.read_at IS NULL AND NOT {CLOSED_ALERT}
        ORDER BY {priority} n.created_at DESC,n.id LIMIT 500",
        columns()
    );
    let mut query = sqlx::query_as(&sql).bind(user);
    if !viewing.is_empty() {
        query = query.bind(sqlx::types::Json(viewing));
    }
    query.fetch_all(pool).await
}

pub async fn acknowledge(pool: &SqlitePool, user: &str, ids: &[String]) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE notifications SET read_at=? WHERE user_id=? AND read_at IS NULL AND id IN (SELECT value FROM json_each(?))")
        .bind(now_iso()).bind(user).bind(sqlx::types::Json(ids)).execute(pool).await?;
    Ok(())
}

pub async fn is_child(pool: &SqlitePool, conversation: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM subagent_runs WHERE child_conversation_id=?)")
        .bind(conversation)
        .fetch_one(pool)
        .await
}
