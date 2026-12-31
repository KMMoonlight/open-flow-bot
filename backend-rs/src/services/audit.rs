use serde_json::Value;
use sqlx::SqlitePool;

use crate::db::now_iso;
use crate::services::redact;

pub async fn record(
    db: &SqlitePool,
    device_id: Option<&str>,
    action: &str,
    target: Option<&str>,
    detail: Value,
) -> Result<(), sqlx::Error> {
    let user_id = if let Some(device_id) = device_id {
        sqlx::query_scalar::<_, String>("SELECT user_id FROM devices WHERE id = ?")
            .bind(device_id)
            .fetch_optional(db)
            .await?
    } else {
        None
    };
    record_scoped(
        db,
        device_id,
        user_id.as_deref(),
        None,
        action,
        target,
        detail,
    )
    .await
}

pub async fn record_scoped<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    device_id: Option<&str>,
    user_id: Option<&str>,
    bot_id: Option<&str>,
    action: &str,
    target: Option<&str>,
    detail: Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO audit_log(device_id, user_id, bot_id, action, target, detail_json, created_at) VALUES(?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(device_id)
    .bind(user_id)
    .bind(bot_id)
    .bind(action)
    .bind(target)
    .bind(redact::redact(&detail.to_string()))
    .bind(now_iso())
    .execute(db)
    .await?;
    Ok(())
}
