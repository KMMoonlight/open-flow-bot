mod write;
use super::now_iso;
use crate::{
    error::{ApiError, ApiResult},
    services::memories::MemoryRow,
};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqliteConnection, SqlitePool};
use ts_rs::TS;
pub use write::*;

#[derive(FromRow)]
pub struct Rule {
    #[sqlx(flatten)]
    pub row: MemoryRow,
    pub revision: i64,
    pub pending: bool,
    pub replaces_id: Option<String>,
    pub replaces_revision: Option<i64>,
    pub valid_from: Option<String>,
    pub expires_at: Option<String>,
    pub confirmed_at: Option<String>,
    pub last_used_at: Option<String>,
}
#[derive(Clone, Serialize, Deserialize, TS, FromRow, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MemoryGrant {
    pub bot_id: String,
    pub team_id: String,
}
#[derive(Serialize, TS, FromRow)]
pub struct MemoryOrigin {
    pub source: String,
    pub conversation_id: Option<String>,
    pub changed_at: String,
    pub revision: i64,
}
#[derive(Serialize, TS, FromRow)]
pub struct MemoryUsage {
    pub memory_id: String,
    pub revision: i64,
    pub bot_id: String,
    pub used_at: String,
    pub content: Option<String>,
}
#[derive(Serialize, TS, FromRow)]
pub struct MemoryDestination {
    pub team_id: String,
    pub name: String,
    pub bot_id: String,
    pub member: String,
}

pub fn missing() -> ApiError {
    ApiError::NotFound("请重新选择记忆和使用范围".into())
}
pub fn stale() -> ApiError {
    ApiError::Conflict("记忆已更新，请刷新后核对".into())
}
pub async fn managed(pool: &SqlitePool, user: &str) -> ApiResult<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM memory_controls WHERE user_id=?)")
            .bind(user)
            .fetch_one(pool)
            .await?,
    )
}
pub async fn prefs(db: &mut SqliteConnection, user: &str) -> ApiResult<(bool, i64)> {
    Ok(
        sqlx::query_as("SELECT inject,revision FROM memory_controls WHERE user_id=?")
            .bind(user)
            .fetch_optional(db)
            .await?
            .unwrap_or((true, 0)),
    )
}
pub async fn imported(pool: &SqlitePool, bot: &str) -> ApiResult<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM memory_imports WHERE bot_id=?)")
            .bind(bot)
            .fetch_one(pool)
            .await?,
    )
}
pub async fn all(db: &mut SqliteConnection, u: &str, bot: Option<&str>) -> ApiResult<Vec<Rule>> {
    Ok(sqlx::query_as("SELECT m.* FROM memories m JOIN bots b ON m.bot_id=b.id AND b.user_id=m.user_id
        WHERE m.user_id=?1 AND (?2 IS NULL OR m.bot_id=?2) ORDER BY m.pending DESC,m.updated_at DESC,m.id")
        .bind(u).bind(bot).fetch_all(db).await?)
}
pub async fn one(db: &mut SqliteConnection, u: &str, id: &str) -> ApiResult<Rule> {
    sqlx::query_as("SELECT * FROM memories WHERE user_id=? AND id=?")
        .bind(u)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(missing)
}
pub async fn grants(db: &mut SqliteConnection, id: &str) -> ApiResult<Vec<MemoryGrant>> {
    Ok(sqlx::query_as(
        "SELECT bot_id,team_id FROM memory_grants WHERE memory_id=? ORDER BY team_id,bot_id",
    )
    .bind(id)
    .fetch_all(db)
    .await?)
}
pub async fn changes(db: &mut SqliteConnection, id: &str) -> ApiResult<Vec<MemoryOrigin>> {
    Ok(sqlx::query_as("SELECT source,conversation_id,changed_at,revision FROM memory_changes WHERE memory_id=? ORDER BY revision DESC LIMIT 20").bind(id).fetch_all(db).await?)
}
pub async fn destinations(db: &mut SqliteConnection, u: &str) -> ApiResult<Vec<MemoryDestination>> {
    Ok(sqlx::query_as("SELECT t.id AS team_id,t.name,b.id AS bot_id,b.name AS member FROM bot_teams t JOIN team_members m ON m.team_id=t.id
        JOIN bots b ON b.user_id=t.user_id AND b.id=m.bot_id WHERE t.user_id=? AND t.chat_id IS NULL AND m.enabled=1 AND b.archived_at IS NULL ORDER BY t.name,b.name")
        .bind(u).fetch_all(db).await?)
}
pub async fn effective(
    db: &mut SqliteConnection,
    u: &str,
    b: &str,
    team: &str,
) -> ApiResult<Vec<Rule>> {
    Ok(sqlx::query_as("SELECT m.* FROM memories m JOIN bots owner ON m.bot_id=owner.id AND owner.user_id=m.user_id
      JOIN bots reader ON reader.id=?2 AND reader.user_id=m.user_id
      WHERE m.user_id=?1 AND reader.archived_at IS NULL AND owner.archived_at IS NULL AND m.pending=0
      AND (m.valid_from IS NULL OR m.valid_from<=?4) AND (m.expires_at IS NULL OR m.expires_at>?4)
      AND ((?3='' AND m.bot_id=?2) OR EXISTS(SELECT 1 FROM memory_grants g WHERE g.memory_id=m.id AND g.bot_id=?2 AND g.team_id=?3
        AND (?3='' OR EXISTS(SELECT 1 FROM team_members tm JOIN bot_teams t ON t.id=tm.team_id
        WHERE tm.team_id=?3 AND t.user_id=?1 AND tm.bot_id=?2 AND tm.enabled=1))))
      ORDER BY m.updated_at DESC,m.id")
      .bind(u).bind(b).bind(team).bind(now_iso()).fetch_all(db).await?)
}
pub async fn uses(pool: &SqlitePool, user: &str, task: &str) -> ApiResult<Vec<MemoryUsage>> {
    let mut tx = pool.begin().await?;
    let (bot,team):(String,String)=sqlx::query_as("SELECT bot_id,'' FROM turns WHERE user_id=?1 AND id=?2 UNION ALL
      SELECT s.bot_id,a.team_id FROM team_assignments a JOIN team_sessions s ON s.id=a.session_id WHERE a.user_id=?1 AND a.id=?2")
        .bind(user).bind(task).fetch_optional(&mut *tx).await?.ok_or_else(missing)?;
    let rows = effective(&mut tx, user, &bot, &team).await?;
    let mut uses: Vec<MemoryUsage> = sqlx::query_as(
        "SELECT memory_id,revision,bot_id,used_at,NULL AS content FROM memory_uses
        WHERE user_id=? AND task_id=? ORDER BY used_at DESC,memory_id",
    )
    .bind(user)
    .bind(task)
    .fetch_all(&mut *tx)
    .await?;
    for item in &mut uses {
        item.content = rows
            .iter()
            .find(|m| m.row.id == item.memory_id && m.revision == item.revision)
            .map(|m| m.row.content.clone());
    }
    tx.commit().await?;
    Ok(uses)
}
pub async fn record(
    pool: &SqlitePool,
    user: &str,
    bot: &str,
    team: &str,
    task: &str,
    selected: &[(String, i64)],
) -> ApiResult<()> {
    if selected.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if !prefs(&mut tx, user).await?.0 {
        return Err(stale());
    }
    let rows = effective(&mut tx, user, bot, team).await?;
    let now = now_iso();
    for (id, v) in selected {
        if !rows.iter().any(|m| &m.row.id == id && m.revision == *v) {
            return Err(stale());
        }
        sqlx::query("INSERT OR IGNORE INTO memory_uses(user_id,task_id,team_id,bot_id,memory_id,revision,used_at)
            VALUES(?,?,?,?,?,?,?)").bind(user).bind(task).bind(team).bind(bot).bind(id).bind(v).bind(&now).execute(&mut *tx).await?;
        sqlx::query("UPDATE memories SET last_used_at=? WHERE user_id=? AND id=?")
            .bind(&now)
            .bind(user)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
