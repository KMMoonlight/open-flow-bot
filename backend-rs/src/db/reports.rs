use crate::error::{ApiError, ApiResult};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sqlx::{SqliteConnection, SqlitePool};
use ts_rs::TS;

#[derive(Clone, Serialize, Deserialize, TS)]
pub struct ReportLink {
    #[serde(default)]
    pub service: Option<String>,
    pub id: String,
    pub revision: i64,
    pub kind: String,
    pub scope: String,
    pub bot_id: String,
    pub account: String,
    pub active: bool,
    pub checked_at: String,
    pub result: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportSchedule {
    pub source: String,
    pub target: String,
    pub timezone: String,
    pub weekday: u32,
    pub time: String,
    pub template: String,
    pub notify_empty: bool,
}
#[derive(Serialize, Deserialize)]
struct ReportPlan {
    pub id: String,
    pub revision: i64,
    pub schedule: ReportSchedule,
    pub state: String,
    pub detail: String,
    pub start: String,
    pub next: String,
    pub read_to: Option<String>,
    pub delivered_to: Option<String>,
    pub catch_up: Option<String>,
}
#[derive(Clone, Serialize, Deserialize, TS)]
pub struct PullSource {
    pub number: i64,
    pub title: String,
    pub url: String,
    pub merged_at: String,
}
#[derive(Clone, Serialize, Deserialize, TS)]
pub struct ReportDraft {
    #[serde(default)]
    pub chat: Option<DocumentSource>,
    #[serde(default)]
    pub files: Vec<DocumentFile>,
    #[serde(default)]
    pub digest: Option<String>,
    pub id: String,
    pub plan: String,
    pub revision: i64,
    pub state: String,
    pub trial: bool,
    pub repo: String,
    pub source: String,
    pub target: String,
    pub start: String,
    pub end: String,
    pub checked_at: String,
    pub pulls: Vec<PullSource>,
    pub body: String,
    pub source_revision: i64,
    pub target_revision: i64,
    pub confirmed_by: Option<String>,
    pub confirmed_at: Option<String>,
    pub approved_version: Option<i64>,
    pub delivery_key: Option<String>,
    pub receipt: Option<String>,
    pub detail: String,
}
#[derive(Serialize, TS)]
pub struct ReportCenter {
    pub documents: Option<String>,
    pub links: Vec<ReportLink>,
    pub drafts: Vec<ReportDraft>,
}
pub trait Record: Serialize + DeserializeOwned {
    const KIND: &'static str;
    fn id(&self) -> &str;
}
macro_rules! record {
    ($ty:ty,$kind:literal) => {
        impl Record for $ty {
            const KIND: &'static str = $kind;
            fn id(&self) -> &str {
                &self.id
            }
        }
    };
}
record!(ReportLink, "link");
record!(ReportPlan, "plan");
record!(ReportDraft, "draft");
pub fn changed() -> ApiError {
    ApiError::Conflict("记录已更新，请刷新后核对当前版本".into())
}
pub fn missing() -> ApiError {
    ApiError::NotFound("请选择当前账号的记录".into())
}
fn decode<T: Record>(s: String) -> ApiResult<T> {
    serde_json::from_str(&s).map_err(ApiError::internal)
}
pub async fn get<T: Record>(db: &mut SqliteConnection, u: &str, id: &str) -> ApiResult<T> {
    let body =
        sqlx::query_scalar("SELECT body FROM weekly_records WHERE user_id=? AND kind=? AND id=?")
            .bind(u)
            .bind(T::KIND)
            .bind(id)
            .fetch_optional(db)
            .await?
            .ok_or_else(missing)?;
    decode(body)
}
pub(crate) async fn all<T: Record>(db: &mut SqliteConnection, u: &str) -> ApiResult<Vec<T>> {
    let list=sqlx::query_scalar("SELECT body FROM weekly_records WHERE user_id=? AND kind=? ORDER BY updated_at DESC,rowid DESC")
        .bind(u).bind(T::KIND).fetch_all(db).await?;
    list.into_iter().map(decode).collect()
}
async fn load(conn: &mut SqliteConnection, u: &str) -> ApiResult<ReportCenter> {
    Ok(ReportCenter {
        documents: None,
        links: all(conn, u).await?,
        drafts: all(conn, u).await?,
    })
}
pub async fn center(pool: &SqlitePool, u: &str) -> ApiResult<ReportCenter> {
    let mut tx = pool.begin().await?;
    let data = load(&mut tx, u).await?;
    tx.commit().await?;
    Ok(data)
}
pub async fn save<T: Record>(db: &mut SqliteConnection, u: &str, v: &T) -> ApiResult<()> {
    sqlx::query("INSERT INTO weekly_records(user_id,kind,id,body,updated_at) VALUES(?,?,?,?,?)
        ON CONFLICT(user_id,kind,id) DO UPDATE SET body=excluded.body,updated_at=excluded.updated_at")
        .bind(u).bind(T::KIND).bind(v.id()).bind(serde_json::to_string(v).map_err(ApiError::internal)?)
        .bind(super::now_iso()).execute(db).await?;
    Ok(())
}
pub async fn bot(db: &mut SqliteConnection, u: &str, id: &str) -> ApiResult<()> {
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM bots b JOIN users u ON u.id=b.user_id
        WHERE b.id=? AND u.id=? AND b.archived_at IS NULL AND u.disabled_at IS NULL)",
    )
    .bind(id)
    .bind(u)
    .fetch_one(db)
    .await?;
    if active { Ok(()) } else { Err(missing()) }
}
pub async fn for_export(pool: &SqlitePool, u: &str) -> ApiResult<serde_json::Value> {
    let mut tx = pool.begin().await?;
    let mut data = serde_json::to_value(load(&mut tx, u).await?).map_err(ApiError::internal)?;
    let plans = all::<ReportPlan>(&mut tx, u).await?;
    tx.commit().await?;
    data["plans"] = serde_json::to_value(plans).map_err(ApiError::internal)?;
    Ok(data)
}
pub async fn revoke(conn: &mut SqliteConnection, u: &str, id: &str) -> ApiResult<()> {
    for mut draft in all::<ReportDraft>(conn, u).await? {
        if draft.state == "confirmed" && (draft.source == id || draft.target == id) {
            draft.invalidate();
            save(conn, u, &draft).await?;
        }
    }
    Ok(())
}
impl ReportDraft {
    pub fn invalidate(&mut self) {
        self.revision += 1;
        self.state = "draft".into();
        self.confirmed_by = None;
        self.confirmed_at = None;
        self.approved_version = None;
        self.delivery_key = None;
        self.digest = None;
        self.detail.clear();
    }
}
pub async fn recover(pool: &SqlitePool) -> ApiResult<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("UPDATE weekly_records SET body=json_set(body,'$.state','uncertain','$.detail','服务已重启，请核对回执','$.revision',json_extract(body,'$.revision')+1)
        WHERE kind='draft' AND json_extract(body,'$.state')='sending'").execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
pub async fn local_receipt(db: &SqlitePool, u: &str, key: &str) -> ApiResult<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT receipt FROM weekly_inbox WHERE user_id=? AND delivery_key=?")
            .bind(u)
            .bind(key)
            .fetch_optional(db)
            .await?,
    )
}
pub async fn remove_secret(conn: &mut SqliteConnection, u: &str, name: &str) -> ApiResult<()> {
    sqlx::query("DELETE FROM secrets WHERE user_id=? AND name=?")
        .bind(format!("weekly:{u}"))
        .bind(name)
        .execute(conn)
        .await?;
    Ok(())
}
pub async fn history(pool: &SqlitePool, u: &str) -> ApiResult<(bool, bool)> {
    Ok(sqlx::query_as(
        "SELECT
         EXISTS(SELECT 1 FROM weekly_records WHERE user_id=?1 AND
           (kind='plan' OR (kind='draft' AND json_extract(body,'$.chat') IS NULL)
            OR (kind='link' AND json_extract(body,'$.kind')!='webdav'))),
         EXISTS(SELECT 1 FROM weekly_records WHERE user_id=?1 AND
           ((kind='draft' AND json_extract(body,'$.chat') IS NOT NULL)
            OR (kind='link' AND json_extract(body,'$.kind')='webdav')))",
    )
    .bind(u)
    .fetch_one(pool)
    .await?)
}

#[derive(Clone, Serialize, Deserialize, TS, sqlx::FromRow)]
pub struct DocumentSource {
    pub conversation: String,
    pub seq: i64,
    pub turn: String,
    pub bot: String,
    pub title: String,
}

#[derive(Clone, Serialize, Deserialize, TS, sqlx::FromRow, PartialEq)]
pub struct DocumentFile {
    pub id: String,
    pub name: String,
    pub sha256: String,
    pub size: i64,
}

pub async fn original(
    db: &mut SqliteConnection,
    user: &str,
    turn: &str,
) -> ApiResult<DocumentSource> {
    sqlx::query_as(
        "SELECT c.id conversation,m.seq,t.id turn,t.bot_id bot,substr(c.title,1,120) title
         FROM messages m JOIN turns t ON t.id=m.turn_id AND t.conversation_id=m.conversation_id
         JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id AND c.bot_id=t.bot_id
         WHERE t.id=? AND t.user_id=? AND c.archived_at IS NULL AND m.role='assistant'
         AND m.draft_content IS NULL AND coalesce(m.tool_calls_json,'[]') IN ('[]','null','')
         AND t.status='completed' ORDER BY m.seq DESC LIMIT 1").bind(turn).bind(user).fetch_optional(db).await?.ok_or_else(missing)
}

pub async fn manifest(
    db: &mut SqliteConnection,
    user: &str,
    files: &[String],
) -> ApiResult<Vec<DocumentFile>> {
    if files.len() > 16 {
        return Err(ApiError::BadRequest("每次投递可选择 16 份文件".into()));
    }
    let rows: Vec<DocumentFile> = sqlx::query_as(
        "SELECT f.id,f.name,f.sha256,f.size FROM files f JOIN json_each(?) j ON f.id=j.value
         WHERE f.user_id=? ORDER BY j.key",
    )
    .bind(sqlx::types::Json(files))
    .bind(user)
    .fetch_all(db)
    .await?;
    if rows.len() != files.len()
        || rows
            .iter()
            .enumerate()
            .any(|(i, f)| files[..i].contains(&f.id))
    {
        return Err(ApiError::Conflict("请重新选择本次投递的文件".into()));
    }
    if rows.iter().map(|r| r.size).sum::<i64>() > 16 * 1024 * 1024 {
        return Err(ApiError::PayloadTooLarge(
            "本次可投递合计 16 MB 的文件".into(),
        ));
    }
    Ok(rows)
}

pub(crate) async fn uncertain_deliveries(
    db: &SqlitePool,
) -> Result<Vec<(String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT user_id,id FROM weekly_records
        WHERE kind='draft' AND json_extract(body,'$.state')='uncertain'",
    )
    .fetch_all(db)
    .await
}
