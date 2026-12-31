use crate::{
    auth::Device,
    db::{models::TurnRow, queue, status::TurnStatus, turns},
    error::{ApiError, ApiResult},
};
use sqlx::{SqliteConnection, SqlitePool};
#[derive(serde::Serialize, sqlx::FromRow, ts_rs::TS)]
pub struct BrowserLogin {
    pub conversation_id: String,
    pub site: String,
    pub expires_at: String,
}

pub fn invalid() -> ApiError {
    ApiError::Conflict("请打开当前浏览器页面，核对控制状态".into())
}

pub async fn active(db: &mut SqliteConnection, d: &Device, tid: &str) -> ApiResult<TurnRow> {
    let t = turns::get(&mut *db, tid)
        .await?
        .filter(|t| t.user_id == d.user_id)
        .ok_or_else(|| ApiError::NotFound("请选择当前账号的任务".into()))?;
    let c = queue::context(db, &d.user_id, &t.conversation_id)
        .await?
        .ok_or_else(invalid)?;
    let valid: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND user_id=? AND revoked_at IS NULL)",
    )
    .bind(&d.id)
    .bind(&d.user_id)
    .fetch_one(db)
    .await?;
    if !valid
        || !c.available
        || c.bot_id != t.bot_id
        || c.active_id.as_deref() != Some(tid)
        || t.origin != "interactive"
        || t.cancel_requested != 0
    {
        return Err(invalid());
    }
    Ok(t)
}
pub async fn hold(pool: &SqlitePool, d: &Device, id: &str, site: &str) -> ApiResult<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if active(&mut tx, d, id).await?.status != TurnStatus::Paused {
        return Err(invalid());
    }
    sqlx::query(
        "INSERT INTO browser_holds(turn_id,user_id,site,phase) VALUES(?,?,?,'held')
        ON CONFLICT(turn_id) DO UPDATE SET phase='held',site=excluded.site,control_count=0",
    )
    .bind(id)
    .bind(&d.user_id)
    .bind(site)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
pub async fn held(pool: &SqlitePool, u: &str, id: &str) -> ApiResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM browser_holds WHERE turn_id=? AND user_id=? AND phase='held')",
    )
    .bind(id)
    .bind(u)
    .fetch_one(pool)
    .await?)
}
pub async fn release(
    db: &mut SqliteConnection,
    u: &str,
    id: &str,
    origin: &str,
    count: i64,
) -> ApiResult<()> {
    let n=sqlx::query("UPDATE browser_holds SET site=?,phase='released',control_count=? WHERE turn_id=? AND user_id=? AND phase='held'")
        .bind(origin).bind(count).bind(id).bind(u).execute(db).await?;
    if n.rows_affected() == 0 {
        return Err(invalid());
    }
    Ok(())
}
pub async fn summary(
    pool: &SqlitePool,
    u: &str,
    tid: &str,
) -> Result<Option<(String, i64)>, sqlx::Error> {
    sqlx::query_as("SELECT site,control_count FROM browser_holds WHERE turn_id=? AND user_id=? AND phase='released'")
        .bind(tid).bind(u).fetch_optional(pool).await
}
pub async fn reset(db: &mut SqliteConnection, u: &str, tid: &str) -> ApiResult<()> {
    sqlx::query("DELETE FROM browser_holds WHERE turn_id=? AND user_id=?")
        .bind(tid)
        .bind(u)
        .execute(db)
        .await?;
    Ok(())
}
pub async fn remember(
    db: &mut SqliteConnection,
    u: &str,
    cid: &str,
    site: &str,
    expires: &str,
) -> ApiResult<()> {
    sqlx::query("INSERT INTO browser_logins(user_id,conversation_id,site,expires_at) VALUES(?,?,?,?)
        ON CONFLICT(conversation_id) DO UPDATE SET site=excluded.site,expires_at=excluded.expires_at")
        .bind(u).bind(cid).bind(site).bind(expires).execute(db).await?;
    Ok(())
}
pub async fn list(pool: &SqlitePool, u: &str) -> ApiResult<Vec<BrowserLogin>> {
    Ok(sqlx::query_as("SELECT conversation_id,site,expires_at FROM browser_logins WHERE user_id=? ORDER BY expires_at DESC")
        .bind(u).fetch_all(pool).await?)
}
pub async fn saved(pool: &SqlitePool, u: &str, cid: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT site FROM browser_logins WHERE user_id=? AND conversation_id=? AND expires_at>?",
    )
    .bind(u)
    .bind(cid)
    .bind(super::now_iso())
    .fetch_optional(pool)
    .await
}
pub async fn expire(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM browser_places WHERE expires_at<=?")
        .bind(super::now_iso())
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM browser_logins WHERE expires_at<=?")
        .bind(super::now_iso())
        .execute(pool)
        .await?;
    Ok(())
}
pub async fn forget(db: &mut SqliteConnection, u: &str, cid: &str) -> ApiResult<()> {
    sqlx::query("DELETE FROM browser_logins WHERE user_id=? AND conversation_id=?")
        .bind(u)
        .bind(cid)
        .execute(db)
        .await?;
    Ok(())
}
pub async fn history(pool: &SqlitePool, user: &str) -> ApiResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM browser_logins WHERE user_id=?1 UNION ALL SELECT 1 FROM browser_places WHERE user_id=?1 UNION ALL SELECT 1 FROM browser_holds h JOIN turns t ON t.id=h.turn_id WHERE h.user_id=?1 AND h.phase='held' AND t.status='paused')")
        .bind(user).fetch_one(pool).await?)
}
