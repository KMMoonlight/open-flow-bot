use super::{now_iso, projects};
use crate::{
    auth::Device,
    error::{ApiError, ApiResult},
    state::AppState,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Serialize, TS, sqlx::FromRow)]
pub struct LookupHit {
    #[sqlx(rename = "ref")]
    pub key: String,
    pub kind: String,
    pub title: String,
    pub source: String,
    pub created_at: String,
    pub snippet: String,
    pub turn: Option<String>,
    pub conversation: Option<String>,
    pub seq: Option<i64>,
    pub project: Option<String>,
    pub bot: Option<String>,
    pub file: Option<String>,
    pub pinned: bool,
    pub latest_turn: Option<String>,
    pub latest_chat: Option<String>,
}
#[derive(Serialize, TS)]
pub struct LookupPage {
    pub items: Vec<LookupHit>,
    pub more: bool,
    pub projects: Vec<projects::ProjectSummary>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Filters {
    pub q: String,
    pub kind: String,
    pub pinned_only: bool,
    pub since: String,
    pub project: String,
    pub offset: u32,
    pub limit: Option<u32>,
}
#[derive(Deserialize, Serialize, TS)]
pub struct SavedStatus {
    pub key: String,
    pub pinned: bool,
}

pub async fn lookup(s: &AppState, d: &Device, f: Filters, key: &str) -> ApiResult<LookupPage> {
    let q = f.q.trim();
    if q.chars().count() > 240
        || !matches!(
            f.kind.as_str(),
            "" | "chat" | "task" | "result" | "file" | "project" | "bot" | "saved"
        )
        || (!f.since.is_empty() && chrono::NaiveDate::parse_from_str(&f.since, "%Y-%m-%d").is_err())
    {
        return Err(ApiError::BadRequest(
            "请缩短关键词或重新选择类型和日期".into(),
        ));
    }
    let limit = f.limit.unwrap_or(30).clamp(1, 60);
    let mut projects = projects::list(&s.db, &s.config, d).await?;
    projects.retain(|p| p.status == "active");
    let memberships: Vec<_> = projects.iter().map(|p| p.membership.as_str()).collect();
    let mut items = sqlx::query_as::<_, LookupHit>(include_str!("lookup.sql"))
        .bind(&d.user_id)
        .bind(q)
        .bind(f.project)
        .bind(f.kind)
        .bind(f.since)
        .bind(sqlx::types::Json(memberships))
        .bind(s.config.review_for(&d.user_id))
        .bind(key)
        .bind(limit + 1)
        .bind(f.offset)
        .bind(f.pinned_only)
        .fetch_all(&s.db)
        .await?;
    let more = items.len() > limit as usize;
    items.truncate(limit as usize);
    Ok(LookupPage {
        items,
        more,
        projects,
    })
}

pub async fn save(s: &AppState, d: &Device, b: SavedStatus) -> ApiResult<SavedStatus> {
    if b.key.is_empty() || b.key.len() > 4096 {
        return Err(ApiError::BadRequest("请选择要固定的结果".into()));
    }
    if b.pinned {
        let result = lookup(
            s,
            d,
            Filters {
                limit: Some(1),
                ..Default::default()
            },
            &b.key,
        )
        .await?;
        if result.items.is_empty() {
            return Err(ApiError::NotFound("内容已更新，请刷新后重新选择".into()));
        }
        sqlx::query(
            "INSERT INTO saved_results(user_id,ref,created_at) VALUES(?,?,?)
            ON CONFLICT(user_id,ref) DO NOTHING",
        )
        .bind(&d.user_id)
        .bind(&b.key)
        .bind(now_iso())
        .execute(&s.db)
        .await?;
    } else {
        sqlx::query("DELETE FROM saved_results WHERE user_id=? AND ref=?")
            .bind(&d.user_id)
            .bind(&b.key)
            .execute(&s.db)
            .await?;
    }
    Ok(b)
}
