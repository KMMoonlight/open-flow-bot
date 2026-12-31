use super::*;
use uuid::Uuid;
pub async fn init(db: &mut SqliteConnection, u: &str) -> ApiResult<()> {
    sqlx::query("INSERT OR IGNORE INTO memory_controls(user_id) VALUES(?)")
        .bind(u)
        .execute(db)
        .await?;
    Ok(())
}
pub async fn mark_imported(db: &mut SqliteConnection, b: &str) -> ApiResult<bool> {
    Ok(
        sqlx::query("INSERT OR IGNORE INTO memory_imports(bot_id) VALUES(?)")
            .bind(b)
            .execute(db)
            .await?
            .rows_affected()
            == 1,
    )
}
pub async fn toggle(db: &mut SqliteConnection, u: &str, v: i64, enabled: bool) -> ApiResult<()> {
    let n = sqlx::query(
        "UPDATE memory_controls SET inject=?, revision=revision+1 WHERE user_id=? AND revision=?",
    )
    .bind(enabled)
    .bind(u)
    .bind(v)
    .execute(db)
    .await?;
    if n.rows_affected() != 1 {
        return Err(stale());
    }
    Ok(())
}
pub async fn suppressed(
    db: &mut SqliteConnection,
    u: &str,
    b: &str,
    digest: &str,
) -> ApiResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM memory_suppressions WHERE user_id=? AND bot_id=? AND digest=?)")
        .bind(u).bind(b).bind(digest).fetch_one(db).await?)
}
pub async fn suppress(db: &mut SqliteConnection, row: &MemoryRow) -> Result<(), sqlx::Error> {
    if row.user_id.is_empty() {
        return Ok(());
    }
    let digest = crate::services::memory_control::fingerprint(&row.content);
    sqlx::query("INSERT OR IGNORE INTO memory_suppressions(user_id,bot_id,digest) VALUES(?,?,?)")
        .bind(&row.user_id)
        .bind(&row.bot_id)
        .bind(digest)
        .execute(db)
        .await?;
    Ok(())
}
pub async fn remove(db: &mut SqliteConnection, row: &MemoryRow) -> ApiResult<()> {
    sqlx::query("DELETE FROM memories WHERE id=? AND user_id=? AND bot_id=?")
        .bind(&row.id)
        .bind(&row.user_id)
        .bind(&row.bot_id)
        .execute(db)
        .await?;
    Ok(())
}
pub async fn remember_origin(
    db: &mut SqliteConnection,
    rule: &Rule,
    device: Option<&str>,
) -> ApiResult<()> {
    let r = &rule.row;
    sqlx::query("INSERT OR IGNORE INTO memory_changes(memory_id,revision,source,conversation_id,device_id,changed_at)
            VALUES(?,?,?,?,?,?)")
        .bind(&r.id).bind(rule.revision).bind(&r.source).bind(&r.source_conversation_id).bind(device).bind(&r.updated_at).execute(db).await?;
    Ok(())
}
pub async fn save(
    db: &mut SqliteConnection,
    rule: &Rule,
    scope: &[MemoryGrant],
    device: Option<&str>,
) -> ApiResult<()> {
    let r = &rule.row;
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM bots WHERE id=? AND user_id=? AND archived_at IS NULL)",
    )
    .bind(&r.bot_id)
    .bind(&r.user_id)
    .fetch_one(&mut *db)
    .await?;
    if !active {
        return Err(missing());
    }
    let n=sqlx::query("INSERT INTO memories(id,user_id,bot_id,content,source,source_conversation_id,embedding_json,embedding_model,created_at,updated_at,
        revision,pending,replaces_id,replaces_revision,valid_from,expires_at,confirmed_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
        ON CONFLICT(id) DO UPDATE SET content=excluded.content,source=excluded.source,source_conversation_id=excluded.source_conversation_id,
        updated_at=excluded.updated_at,embedding_json=excluded.embedding_json,embedding_model=excluded.embedding_model,
        revision=excluded.revision,pending=excluded.pending,replaces_id=excluded.replaces_id,replaces_revision=excluded.replaces_revision,
        valid_from=excluded.valid_from,expires_at=excluded.expires_at,confirmed_at=excluded.confirmed_at
        WHERE memories.user_id=excluded.user_id AND memories.bot_id=excluded.bot_id AND memories.revision=excluded.revision-1")
        .bind(&r.id).bind(&r.user_id).bind(&r.bot_id).bind(&r.content).bind(&r.source).bind(&r.source_conversation_id)
        .bind(&r.embedding_json).bind(&r.embedding_model).bind(&r.created_at).bind(&r.updated_at).bind(rule.revision)
        .bind(rule.pending).bind(&rule.replaces_id).bind(rule.replaces_revision).bind(&rule.valid_from).bind(&rule.expires_at).bind(&rule.confirmed_at)
        .execute(&mut *db).await.map_err(|e|if e.as_database_error().is_some_and(|d|d.is_unique_violation()){stale()}else{e.into()})?;
    if n.rows_affected() != 1 {
        return Err(stale());
    }
    sqlx::query("DELETE FROM memory_grants WHERE memory_id=?")
        .bind(&r.id)
        .execute(&mut *db)
        .await?;
    for grant in scope {
        let n=sqlx::query("INSERT OR IGNORE INTO memory_grants(memory_id,bot_id,team_id)
            SELECT ?1,b.id,?3 FROM bots b WHERE b.user_id=?4 AND b.id=?2 AND b.archived_at IS NULL AND
            ((?3='' AND b.id<>?5) OR EXISTS(SELECT 1 FROM bot_teams t JOIN team_members m ON m.team_id=t.id
             WHERE t.id=?3 AND t.user_id=?4 AND m.bot_id=b.id AND m.enabled=1))")
            .bind(&r.id).bind(&grant.bot_id).bind(&grant.team_id).bind(&r.user_id).bind(&r.bot_id).execute(&mut *db).await?;
        if n.rows_affected() != 1 {
            return Err(missing());
        }
    }
    remember_origin(db, rule, device).await
}
pub async fn set_vector(
    pool: &SqlitePool,
    row: &MemoryRow,
    v: i64,
    json: &str,
    model: &str,
) -> ApiResult<()> {
    sqlx::query("UPDATE memories SET embedding_json=?, embedding_model=? WHERE id=? AND user_id=? AND revision=? AND pending=0")
        .bind(json).bind(model).bind(&row.id).bind(&row.user_id).bind(v).execute(pool).await?;
    Ok(())
}

#[derive(FromRow)]
pub struct PendingSync {
    pub memory_id: String,
    pub bot_id: String,
    pub action: String,
    pub receipt: String,
}
pub async fn enqueue(db: &mut SqliteConnection, row: &MemoryRow, action: &str) -> ApiResult<()> {
    sqlx::query("UPDATE memories SET mirrored=? WHERE id=?")
        .bind(action != "delete")
        .bind(&row.id)
        .execute(&mut *db)
        .await?;
    sqlx::query("INSERT INTO memory_outbox(memory_id,user_id,bot_id,action,receipt,pending_at) VALUES(?,?,?,?,?,?)
      ON CONFLICT(memory_id) DO UPDATE SET action=excluded.action,receipt=excluded.receipt,pending_at=excluded.pending_at")
        .bind(&row.id).bind(&row.user_id).bind(&row.bot_id).bind(action).bind(Uuid::new_v4().to_string()).bind(now_iso()).execute(db).await?;
    Ok(())
}
pub async fn pending(db: &mut SqliteConnection, u: &str) -> ApiResult<Vec<PendingSync>> {
    Ok(sqlx::query_as("SELECT memory_id,bot_id,action,receipt FROM memory_outbox WHERE user_id=? ORDER BY pending_at")
        .bind(u).fetch_all(db).await?)
}
pub async fn settled(pool: &SqlitePool, receipt: &str) -> ApiResult<()> {
    sqlx::query("DELETE FROM memory_outbox WHERE receipt=?")
        .bind(receipt)
        .execute(pool)
        .await?;
    Ok(())
}
pub async fn waiting_users(pool: &SqlitePool) -> ApiResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT DISTINCT o.user_id FROM memory_outbox o JOIN users u ON u.id=o.user_id WHERE u.disabled_at IS NULL")
        .fetch_all(pool).await?)
}

pub async fn has_mirror(db: &mut SqliteConnection, id: &str) -> ApiResult<bool> {
    Ok(
        sqlx::query_scalar("SELECT mirrored FROM memories WHERE id=?")
            .bind(id)
            .fetch_one(db)
            .await?,
    )
}
pub async fn expire(pool: &SqlitePool) -> ApiResult<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let rows:Vec<MemoryRow>=sqlx::query_as("SELECT m.* FROM memories m JOIN memory_controls c ON c.user_id=m.user_id WHERE m.mirrored=1 AND m.expires_at<=?")
        .bind(now_iso()).fetch_all(&mut *tx).await?;
    for row in &rows {
        enqueue(&mut tx, row, "delete").await?;
    }
    tx.commit().await?;
    Ok(())
}
