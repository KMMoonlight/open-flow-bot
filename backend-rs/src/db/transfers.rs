use super::{now_iso, queue};
use crate::{
    auth::Device,
    error::{ApiError, ApiResult},
    services::conversation_queue::{MAX_CHARS, MAX_FILES},
    state::AppState,
};
use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};
use ts_rs::TS;

#[derive(Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TransferRequest {
    pub id: String,
    pub conversation_id: Option<String>,
    pub bot_id: String,
    pub text: String,
    pub files: Vec<String>,
}
#[derive(Serialize, TS, sqlx::FromRow)]
pub struct TransferNote {
    pub id: String,
    pub conversation_id: Option<String>,
    pub bot_id: String,
    pub title: String,
    pub mine: bool,
    pub busy: bool,
    pub chars: i64,
    pub files: i64,
    pub created_at: String,
    pub expires_at: String,
}
#[derive(Serialize, TS)]
pub struct Transfers {
    pub items: Vec<TransferNote>,
    pub enabled: bool,
}
#[derive(Serialize, Deserialize, TS)]
pub struct DraftReference {
    pub id: String,
    pub name: String,
}
#[derive(Serialize, Deserialize, TS)]
pub struct TransferredDraft {
    pub conversation_id: Option<String>,
    pub bot_id: String,
    pub text: String,
    pub files: Vec<DraftReference>,
}

fn scope(user: &str) -> String {
    format!("draft-transfer:{user}")
}
fn permitted(s: &AppState, d: &Device) -> bool {
    s.config.permits("draft_transfer", &d.user_id) && s.secrets.enabled()
}
fn unavailable() -> ApiError {
    ApiError::ServiceUnavailable("请在当前设备继续编辑草稿，连接恢复后可再次传递。".into())
}
fn missing() -> ApiError {
    ApiError::NotFound("请打开最新的草稿列表。".into())
}
fn later(hours: i64) -> String {
    (chrono::Utc::now() + chrono::Duration::hours(hours))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
pub async fn expire(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM draft_transfers WHERE expires_at<=?")
        .bind(now_iso())
        .execute(db)
        .await?;
    Ok(())
}
pub async fn history(db: &SqlitePool, user: &str) -> ApiResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM draft_transfers WHERE user_id=? AND expires_at>?)",
    )
    .bind(user)
    .bind(now_iso())
    .fetch_one(db)
    .await?)
}
pub async fn list(s: &AppState, d: &Device) -> ApiResult<Transfers> {
    expire(&s.db).await?;
    let now = now_iso();
    let items=sqlx::query_as("SELECT t.id,t.conversation_id,t.bot_id,COALESCE(NULLIF(c.title,''),b.name) title,t.sender=? mine,
      COALESCE(t.claimant<>? AND t.until_at>?,0) busy,t.chars,t.files,t.created_at,t.expires_at FROM draft_transfers t
      JOIN bots b ON b.id=t.bot_id AND b.user_id=t.user_id AND b.archived_at IS NULL
      LEFT JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id AND c.bot_id=t.bot_id AND c.archived_at IS NULL
      WHERE t.user_id=? AND t.expires_at>? AND (t.conversation_id IS NULL OR c.id IS NOT NULL) ORDER BY t.created_at DESC")
      .bind(&d.id).bind(&d.id).bind(&now).bind(&d.user_id).bind(&now).fetch_all(&s.db).await?;
    Ok(Transfers {
        items,
        enabled: permitted(s, d),
    })
}

async fn valid(
    db: &mut SqliteConnection,
    d: &Device,
    bot: &str,
    chat: Option<&str>,
) -> ApiResult<()> {
    let ready:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM bots b JOIN users u ON u.id=b.user_id AND u.disabled_at IS NULL
     JOIN devices d ON d.user_id=b.user_id AND d.id=? AND d.revoked_at IS NULL AND d.token_hash=?
     WHERE b.id=? AND b.user_id=? AND b.archived_at IS NULL)")
        .bind(&d.id).bind(&d.token_hash).bind(bot).bind(&d.user_id).fetch_one(&mut *db).await?;
    if !ready {
        return Err(missing());
    }
    if let Some(id) = chat {
        queue::context(db, &d.user_id, id)
            .await?
            .filter(|c| c.available && c.bot_id == bot)
            .ok_or_else(missing)?;
    }
    Ok(())
}

pub async fn save(s: &AppState, d: &Device, v: TransferRequest) -> ApiResult<()> {
    if !permitted(s, d) {
        return Err(unavailable());
    }
    if uuid::Uuid::parse_str(&v.id).is_err()
        || v.id.len() != 36
        || v.text.chars().count() > MAX_CHARS
        || v.text.trim().is_empty() && v.files.is_empty()
        || v.files.len() > MAX_FILES
        || v.files.iter().any(|id| id.len() > 128)
    {
        return Err(ApiError::BadRequest(
            "请传递 32000 字以内的草稿，最多附带 16 个文件。".into(),
        ));
    }
    let u = &d.user_id;
    let mut tx = s.db.begin_with("BEGIN IMMEDIATE").await?;
    valid(&mut tx, d, &v.bot_id, v.conversation_id.as_deref()).await?;
    let names = queue::file_names(&mut tx, u, &v.files).await?;
    if names.len() != v.files.len() {
        return Err(ApiError::BadRequest("请重新选择已上传的附件。".into()));
    }
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM draft_transfers WHERE user_id=? AND expires_at>?")
            .bind(u)
            .bind(now_iso())
            .fetch_one(&mut *tx)
            .await?;
    if count >= 10 {
        return Err(ApiError::TooManyRequests(
            "请先接收或移除一份跨设备草稿。".into(),
        ));
    }
    let files = v
        .files
        .iter()
        .map(|f| {
            names
                .iter()
                .find(|(id, _)| id == f)
                .map(|(id, name)| DraftReference {
                    id: id.clone(),
                    name: name.clone(),
                })
                .ok_or_else(missing)
        })
        .collect::<ApiResult<Vec<_>>>()?;
    let inserted=sqlx::query("INSERT INTO draft_transfers(id,user_id,sender,bot_id,conversation_id,chars,files,created_at,expires_at) VALUES(?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO NOTHING")
        .bind(&v.id).bind(u).bind(&d.id).bind(&v.bot_id).bind(&v.conversation_id).bind(v.text.chars().count() as i64).bind(files.len() as i64)
        .bind(now_iso()).bind(later(24)).execute(&mut *tx).await?;
    if inserted.rows_affected() == 0 {
        return Err(ApiError::Conflict(
            "草稿列表已更新，请打开跨设备接续。".into(),
        ));
    }
    let raw = serde_json::to_string(&TransferredDraft {
        bot_id: v.bot_id,
        conversation_id: v.conversation_id,
        text: v.text,
        files,
    })
    .map_err(ApiError::internal)?;
    s.secrets
        .put_in(&mut *tx, &scope(u), &v.id, &raw)
        .await
        .map_err(|_| unavailable())?;
    tx.commit().await?;
    Ok(())
}

pub async fn take(s: &AppState, d: &Device, id: &str) -> ApiResult<TransferredDraft> {
    if !permitted(s, d) {
        return Err(unavailable());
    }
    let u = &d.user_id;
    let raw = s
        .secrets
        .get(&scope(u), id)
        .await
        .map_err(|_| unavailable())?
        .ok_or_else(missing)?;
    let draft: TransferredDraft = serde_json::from_str(&raw).map_err(ApiError::internal)?;
    let mut tx = s.db.begin_with("BEGIN IMMEDIATE").await?;
    valid(&mut tx, d, &draft.bot_id, draft.conversation_id.as_deref()).await?;
    let until = (chrono::Utc::now() + chrono::Duration::minutes(2))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let now = now_iso();
    let row = sqlx::query(
        "UPDATE draft_transfers SET claimant=?,until_at=? WHERE id=? AND user_id=? AND expires_at>?
     AND (claimant IS NULL OR claimant=? OR until_at<=?)",
    )
    .bind(&d.id)
    .bind(until)
    .bind(id)
    .bind(u)
    .bind(&now)
    .bind(&d.id)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    if row.rows_affected() == 0 {
        return Err(ApiError::Conflict(
            "接续状态已更新，请刷新草稿列表。".into(),
        ));
    }
    tx.commit().await?;
    Ok(draft)
}
pub async fn remove(db: &SqlitePool, d: &Device, id: &str) -> ApiResult<()> {
    sqlx::query("DELETE FROM draft_transfers WHERE user_id=? AND id=?")
        .bind(&d.user_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}
