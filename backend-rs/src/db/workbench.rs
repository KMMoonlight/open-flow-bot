use super::now_iso;
use crate::error::ApiResult;
use sqlx::{FromRow, SqlitePool};

#[derive(Debug, Clone, FromRow, serde::Serialize, ts_rs::TS)]
pub struct DevTree {
    pub id: String,
    pub source_turn: Option<String>,
    pub conversation_id: String,
    pub directory: String,
    pub branch: String,
    pub base: String,
}
pub async fn tree(
    db: &SqlitePool,
    user: &str,
    turn: &str,
    conversation: &str,
) -> ApiResult<Option<DevTree>> {
    Ok(sqlx::query_as(
        "SELECT id,source_turn,conversation_id,directory,branch,base FROM dev_worktrees
        WHERE user_id=? AND (source_turn=? OR conversation_id=?)",
    )
    .bind(user)
    .bind(turn)
    .bind(conversation)
    .fetch_optional(db)
    .await?)
}
pub async fn bound(
    db: &SqlitePool,
    user: &str,
    conversation: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT directory FROM dev_worktrees WHERE user_id=? AND conversation_id=?")
        .bind(user)
        .bind(conversation)
        .fetch_optional(db)
        .await
}
pub async fn record_tree(db: &SqlitePool, user: &str, bot: &str, row: &DevTree) -> ApiResult<()> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let now = now_iso();
    let title = format!("工作树 · {}", row.id.chars().take(8).collect::<String>());
    super::conversations::create_in(&mut tx, &row.conversation_id, user, bot, &title, &now).await?;
    sqlx::query("INSERT INTO dev_worktrees(id,user_id,source_turn,conversation_id,directory,branch,base,created_at)
        VALUES(?,?,?,?,?,?,?,?)")
        .bind(&row.id).bind(user).bind(&row.source_turn).bind(&row.conversation_id)
        .bind(&row.directory).bind(&row.branch).bind(&row.base).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct CodeEdit {
    pub summary: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, ts_rs::TS)]
pub struct CodeThread {
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub edit: Option<CodeEdit>,
    #[serde(default)]
    pub turn: String,
    pub thread: Option<String>,
    pub branch: String,
    pub head: String,
    pub billing: String,
    pub writable: bool,
    pub usage: Option<i64>,
    pub stage: String,
    pub title: String,
}
#[derive(Debug, Clone, FromRow, serde::Serialize, ts_rs::TS)]
pub struct DevSession {
    #[sqlx(json(nullable))]
    pub code: Option<CodeThread>,
    pub id: String,
    pub kind: String,
    pub revision: String,
    pub status: String,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub created_at: String,
    pub expires_at: String,
}
pub async fn insert(
    db: &SqlitePool,
    user: &str,
    turn: &str,
    scope: &str,
    device: &str,
    r: &DevSession,
) -> ApiResult<()> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM dev_sessions WHERE user_id=? AND turn_id=? AND status='running'",
    )
    .bind(user)
    .bind(turn)
    .fetch_one(&mut *tx)
    .await?;
    if count >= 8 {
        return Err(crate::error::ApiError::TooManyRequests(
            "请结束一个运行会话后继续。".into(),
        ));
    }
    sqlx::query("INSERT INTO dev_sessions(id,user_id,turn_id,device_id,scope,kind,revision,status,created_at,expires_at,code)
        VALUES(?,?,?,?,?,?,?,?,?,?,?)")
        .bind(&r.id).bind(user).bind(turn).bind(device).bind(scope).bind(if r.code.is_some(){"cli"}else{r.kind.as_str()}).bind(&r.revision)
        .bind(&r.status).bind(&r.created_at).bind(&r.expires_at).bind(r.code.as_ref().map(sqlx::types::Json)).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM dev_sessions WHERE rowid IN (SELECT rowid FROM dev_sessions WHERE user_id=? AND turn_id=?
        AND status!='running' AND code IS NULL ORDER BY created_at DESC,rowid DESC LIMIT -1 OFFSET 25)")
        .bind(user).bind(turn).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
pub async fn finish(db: &SqlitePool, user: &str, r: &DevSession) -> ApiResult<()> {
    sqlx::query("UPDATE dev_sessions SET status=?,stdout=?,stderr=?,exit_code=?,code=? WHERE user_id=? AND id=? AND status='running'")
        .bind(&r.status).bind(&r.stdout).bind(&r.stderr).bind(r.exit_code).bind(r.code.as_ref().map(sqlx::types::Json)).bind(user).bind(&r.id).execute(db).await?;
    Ok(())
}
pub async fn recent(db: &SqlitePool, user: &str, turn: &str) -> ApiResult<Vec<DevSession>> {
    Ok(sqlx::query_as(
        "SELECT id,kind,code,revision,status,stdout,stderr,exit_code,created_at,expires_at
        FROM dev_sessions WHERE user_id=? AND turn_id=? AND code IS NULL
        ORDER BY status='running' DESC,created_at DESC,rowid DESC LIMIT 25",
    )
    .bind(user)
    .bind(turn)
    .fetch_all(db)
    .await?)
}
pub async fn session(
    db: &SqlitePool,
    user: &str,
    turn: &str,
    id: &str,
) -> ApiResult<Option<DevSession>> {
    Ok(sqlx::query_as("SELECT id,CASE WHEN code IS NOT NULL THEN 'codex' ELSE kind END kind,code,revision,status,stdout,stderr,exit_code,created_at,expires_at
        FROM dev_sessions WHERE user_id=? AND turn_id=? AND id=?")
       .bind(user).bind(turn).bind(id).fetch_optional(db).await?)
}
pub async fn history(db: &SqlitePool, user: &str) -> ApiResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM dev_sessions WHERE user_id=? UNION ALL SELECT 1 FROM dev_worktrees WHERE user_id=?)")
       .bind(user).bind(user).fetch_one(db).await?)
}
#[derive(FromRow)]
pub struct Running {
    pub writable: bool,
    pub id: String,
    pub user_id: String,
    pub turn_id: String,
    pub scope: String,
    pub device_id: String,
    pub kind: String,
    pub expires_at: String,
}
pub async fn running(db: &SqlitePool) -> ApiResult<Vec<Running>> {
    Ok(sqlx::query_as("SELECT id,user_id,turn_id,scope,device_id,CASE WHEN code IS NOT NULL THEN 'codex' ELSE kind END kind,expires_at,COALESCE(json_extract(code,'$.writable'),0) writable FROM dev_sessions WHERE status='running'").fetch_all(db).await?)
}
pub async fn terminate(db: &SqlitePool, user: &str, id: &str, status: &str) -> ApiResult<()> {
    sqlx::query("UPDATE dev_sessions SET status=? WHERE id=? AND user_id=? AND status='running'")
        .bind(status)
        .bind(id)
        .bind(user)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn running_one(
    db: &SqlitePool,
    user: &str,
    turn: &str,
    id: &str,
) -> ApiResult<Option<Running>> {
    Ok(sqlx::query_as("SELECT id,user_id,turn_id,scope,device_id,CASE WHEN code IS NOT NULL THEN 'codex' ELSE kind END kind,expires_at,COALESCE(json_extract(code,'$.writable'),0) writable FROM dev_sessions WHERE status='running'
        AND user_id=? AND turn_id=? AND id=?").bind(user).bind(turn).bind(id).fetch_optional(db).await?)
}

pub async fn cleanup(db: &SqlitePool) -> ApiResult<Vec<(String, String, String)>> {
    Ok(
        sqlx::query_as("SELECT id,scope,kind FROM dev_cleanup LIMIT 128")
            .fetch_all(db)
            .await?,
    )
}
pub async fn cleared(db: &SqlitePool, id: &str) -> ApiResult<()> {
    sqlx::query("DELETE FROM dev_cleanup WHERE id=?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn code_runs(
    db: &SqlitePool,
    user: &str,
    conversation: &str,
    scope: &str,
) -> ApiResult<Vec<DevSession>> {
    Ok(sqlx::query_as("SELECT d.id,'codex' kind,d.code,d.revision,d.status,d.stdout,d.stderr,d.exit_code,d.created_at,d.expires_at
        FROM dev_sessions d JOIN turns t ON d.turn_id=t.id AND d.user_id=t.user_id
        JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id
        WHERE d.user_id=? AND t.conversation_id=? AND d.scope=? AND d.code IS NOT NULL AND c.archived_at IS NULL
        ORDER BY d.created_at DESC,d.rowid DESC LIMIT 100")
       .bind(user).bind(conversation).bind(scope).fetch_all(db).await?)
}
