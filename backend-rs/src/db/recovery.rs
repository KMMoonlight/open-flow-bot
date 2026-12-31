use serde::Serialize;
use sqlx::{SqliteConnection, SqlitePool};
use ts_rs::TS;

#[derive(Debug, Serialize, TS, sqlx::FromRow)]
pub struct RecoveryReceipt {
    pub id: String,
    pub target_id: String,
    pub backup_id: String,
    #[serde(skip)]
    #[ts(skip)]
    pub version: String,
    pub changes: i64,
    pub status: String,
    pub created_at: String,
    pub expires_at: String,
    pub finished_at: Option<String>,
}
const COLUMNS: &str =
    "id,target_id,backup_id,version,changes,status,created_at,expires_at,finished_at";
pub async fn applying(db: &mut SqliteConnection, user: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM workspace_recoveries WHERE user_id=? AND status='applying')",
    )
    .bind(user)
    .fetch_one(db)
    .await
}
pub async fn available(db: &mut SqliteConnection, user: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT id FROM users WHERE id=?1 AND disabled_at IS NULL)
   AND NOT EXISTS(SELECT 1 FROM turns WHERE user_id=?1 AND status IN ('queued','running','waiting_approval','paused'))
   AND NOT EXISTS(SELECT 1 FROM workspace_recoveries WHERE user_id=?1 AND status='applying')")
   .bind(user).fetch_one(db).await
}
pub async fn insert(
    db: &mut SqliteConnection,
    user: &str,
    r: &RecoveryReceipt,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO workspace_recoveries(id,user_id,target_id,backup_id,version,changes,status,created_at,expires_at)
   VALUES(?,?,?,?,?,?,'prepared',?,?)").bind(&r.id).bind(user).bind(&r.target_id).bind(&r.backup_id).bind(&r.version)
    .bind(r.changes).bind(&r.created_at).bind(&r.expires_at).execute(db).await?;
    Ok(())
}
pub async fn get(
    db: &mut SqliteConnection,
    user: &str,
    target: &str,
    id: &str,
) -> Result<Option<RecoveryReceipt>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM workspace_recoveries WHERE user_id=? AND target_id=? AND id=?"
    ))
    .bind(user)
    .bind(target)
    .bind(id)
    .fetch_optional(db)
    .await
}
pub async fn claim(db: &mut SqliteConnection, user: &str, id: &str) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query(
        "UPDATE workspace_recoveries SET status='applying' WHERE user_id=? AND id=?
   AND status='prepared' AND expires_at>?",
    )
    .bind(user)
    .bind(id)
    .bind(super::now_iso())
    .execute(db)
    .await?
    .rows_affected()
        == 1)
}
pub async fn finish(
    db: &mut SqliteConnection,
    user: &str,
    id: &str,
    status: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE workspace_recoveries SET status=?,finished_at=? WHERE user_id=? AND id=? AND status='applying'")
    .bind(status).bind(super::now_iso()).bind(user).bind(id).execute(db).await?;
    Ok(())
}
pub async fn recover(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE workspace_recoveries SET status='interrupted',finished_at=? WHERE status='applying'").bind(super::now_iso()).execute(db).await?;
    Ok(())
}
pub async fn history(
    db: &SqlitePool,
    user: &str,
    limit: i64,
) -> Result<Vec<RecoveryReceipt>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM workspace_recoveries WHERE user_id=? ORDER BY rowid DESC LIMIT ?"
    ))
    .bind(user)
    .bind(limit)
    .fetch_all(db)
    .await
}
