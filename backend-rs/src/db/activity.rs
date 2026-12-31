use super::{notifications::CLOSED_ALERT, now_iso, web_push::WebSubscription};
use crate::auth::Device;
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

pub async fn visibility(
    pool: &SqlitePool,
    d: &Device,
    tab: &str,
    visible: bool,
) -> Result<(), sqlx::Error> {
    if !visible {
        sqlx::query("DELETE FROM active_views WHERE device_id=? AND tab=?")
            .bind(&d.id)
            .bind(tab)
            .execute(pool)
            .await?;
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM active_views WHERE expires<=unixepoch()")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO active_views(device_id,tab,expires)
        SELECT id,?,unixepoch()+32 FROM devices WHERE id=? AND revoked_at IS NULL
        AND ((SELECT count(*) FROM active_views WHERE device_id=?)<64 OR EXISTS
        (SELECT 1 FROM active_views WHERE device_id=? AND tab=?))
        ON CONFLICT(device_id,tab) DO UPDATE SET expires=excluded.expires",
    )
    .bind(tab)
    .bind(&d.id)
    .bind(&d.id)
    .bind(&d.id)
    .bind(tab)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}
pub async fn present(pool: &SqlitePool, user: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM active_views v JOIN devices d
        ON d.id=v.device_id WHERE d.user_id=? AND d.revoked_at IS NULL AND v.expires>unixepoch())",
    )
    .bind(user)
    .fetch_one(pool)
    .await
}

pub async fn is_child(pool: &SqlitePool, conversation: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM subagent_runs WHERE child_conversation_id=?)")
        .bind(conversation)
        .fetch_one(pool)
        .await
}

pub async fn reserve(
    pool: &SqlitePool,
    row: &WebSubscription,
    notice: &str,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM push_notices WHERE sent_at<unixepoch()-86400")
        .execute(&mut *tx)
        .await?;
    let n=sqlx::query("INSERT OR IGNORE INTO push_notices(device_id,notice_id,revision,sent_at)
        SELECT s.device_id,n.id,s.revision,unixepoch() FROM web_subscriptions s
        JOIN notifications n ON n.user_id=s.user_id WHERE s.device_id=? AND s.revision=? AND n.id=? AND n.read_at IS NULL")
        .bind(&row.device_id).bind(&row.revision).bind(notice).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(n.rows_affected() == 1)
}

pub async fn drop_notice(
    pool: &SqlitePool,
    row: &WebSubscription,
    notice: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM push_notices WHERE device_id=? AND notice_id=? AND revision=?")
        .bind(&row.device_id)
        .bind(notice)
        .bind(&row.revision)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn pushed(
    pool: &SqlitePool,
    d: &Device,
    received: i64,
) -> Result<Option<ActivityItem>, sqlx::Error> {
    let mut items:Vec<ActivityItem>=sqlx::query_as(&format!("{}
        JOIN push_notices p ON p.notice_id=n.id
        JOIN web_subscriptions s ON s.device_id=p.device_id AND s.revision=p.revision AND s.user_id=n.user_id
        WHERE n.user_id=? AND s.device_id=? AND n.read_at IS NULL AND NOT {CLOSED_ALERT}
            AND p.sent_at BETWEEN unixepoch()-86400 AND ? ORDER BY p.sent_at DESC LIMIT 2",columns()))
        .bind(&d.user_id).bind(&d.id).bind(received).fetch_all(pool).await?;
    Ok(if items.len() == 1 { items.pop() } else { None })
}
