use crate::{
    auth::Device,
    error::{ApiError, ApiResult},
};
use sqlx::{SqliteConnection, SqlitePool};
#[derive(sqlx::FromRow, serde::Serialize, ts_rs::TS)]
pub struct WebSubscription {
    pub device_id: String,
    pub revision: String,
    pub quiet_from: Option<String>,
    pub quiet_to: Option<String>,
    pub timezone: String,
    pub last_status: Option<String>,
    pub last_attempt: Option<String>,
}
pub fn stale() -> ApiError {
    ApiError::Conflict("设备订阅已更新，请刷新通知设置".into())
}
pub async fn active(pool: &SqlitePool, u: &str) -> ApiResult<Vec<WebSubscription>> {
    Ok(sqlx::query_as("SELECT s.* FROM web_subscriptions s JOIN devices d ON s.device_id=d.id AND d.user_id=s.user_id
        JOIN users u ON u.id=d.user_id WHERE s.user_id=? AND u.disabled_at IS NULL AND d.revoked_at IS NULL")
        .bind(u).fetch_all(pool).await?)
}
pub async fn valid(pool: &SqlitePool, row: &WebSubscription, u: &str) -> ApiResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM web_subscriptions s JOIN devices d ON s.device_id=d.id AND d.user_id=s.user_id
        JOIN users u ON u.id=d.user_id WHERE s.device_id=? AND s.revision=? AND s.user_id=? AND u.disabled_at IS NULL AND d.revoked_at IS NULL)")
        .bind(&row.device_id).bind(&row.revision).bind(u).fetch_one(pool).await?)
}
pub async fn change(
    db: &mut SqliteConnection,
    d: &Device,
    req: &crate::services::web_push::WebPushChange,
    hash: Option<&str>,
) -> ApiResult<()> {
    let current: Option<String> = sqlx::query_scalar(
        "SELECT revision FROM web_subscriptions WHERE device_id=? AND user_id=?",
    )
    .bind(&d.id)
    .bind(&d.user_id)
    .fetch_optional(&mut *db)
    .await?;
    if current != req.revision {
        return Err(stale());
    }
    let version = uuid::Uuid::new_v4().simple().to_string();
    if req.action == "disable" {
        sqlx::query("DELETE FROM web_subscriptions WHERE user_id=? AND device_id=?")
            .bind(&d.user_id)
            .bind(&d.id)
            .execute(db)
            .await?;
        return Ok(());
    }
    let zone = req.timezone.as_deref().unwrap_or("UTC");
    if let Some(hash) = hash {
        let n=sqlx::query("INSERT INTO web_subscriptions(device_id,user_id,fingerprint,revision,quiet_from,quiet_to,timezone)
            SELECT d.id,d.user_id,?,?,?,?,? FROM devices d JOIN users u ON d.user_id=u.id
            WHERE d.id=? AND d.user_id=? AND d.revoked_at IS NULL AND u.disabled_at IS NULL
            ON CONFLICT(device_id) DO UPDATE SET fingerprint=excluded.fingerprint,revision=excluded.revision,
            quiet_from=excluded.quiet_from,quiet_to=excluded.quiet_to,timezone=excluded.timezone,last_status=NULL,last_attempt=NULL")
            .bind(hash).bind(version).bind(&req.quiet_from).bind(&req.quiet_to).bind(zone).bind(&d.id).bind(&d.user_id)
            .execute(db).await.map_err(|e|if e.as_database_error().is_some_and(|d|d.is_unique_violation()){stale()}else{e.into()})?;
        if n.rows_affected() != 1 {
            return Err(stale());
        }
    } else {
        let n=sqlx::query("UPDATE web_subscriptions SET revision=?,quiet_from=?,quiet_to=?,timezone=? WHERE user_id=? AND device_id=?")
            .bind(version).bind(&req.quiet_from).bind(&req.quiet_to).bind(zone).bind(&d.user_id).bind(&d.id).execute(db).await?;
        if n.rows_affected() != 1 {
            return Err(stale());
        }
    }
    Ok(())
}
pub async fn receipt(pool: &SqlitePool, s: &WebSubscription, status: &str) -> ApiResult<()> {
    if status == "expired" {
        sqlx::query("DELETE FROM web_subscriptions WHERE device_id=? AND revision=?")
            .bind(&s.device_id)
            .bind(&s.revision)
            .execute(pool)
            .await?;
    } else {
        sqlx::query("UPDATE web_subscriptions SET last_status=?,last_attempt=? WHERE device_id=? AND revision=?")
            .bind(status).bind(super::now_iso()).bind(&s.device_id).bind(&s.revision).execute(pool).await?;
    }
    Ok(())
}
