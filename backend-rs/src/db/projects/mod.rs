mod actions;
pub mod exchanges;
mod grants;
pub mod session;
mod sources;
pub use actions::{change, create};
pub use grants::{Outcome, finish, live, recover};
pub use sources::{choices, preview};

use super::now_iso;
use crate::{
    auth::Device,
    config::Config,
    error::{ApiError, ApiResult},
    services::audit,
};
use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};
use ts_rs::TS;

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NewProject {
    pub title: String,
    pub bot_id: String,
}
#[derive(Serialize, TS, sqlx::FromRow)]
pub struct ProjectSummary {
    pub id: String,
    pub title: String,
    pub owner_name: String,
    pub membership: String,
    pub role: String,
    pub status: String,
    pub revision: i64,
    pub updated_at: String,
}
#[derive(Serialize, TS, sqlx::FromRow)]
pub struct ProjectMember {
    pub id: String,
    pub name: String,
    pub role: String,
    pub status: String,
}
#[derive(Serialize, TS, sqlx::FromRow)]
pub struct ProjectItem {
    pub id: String,
    pub seq: i64,
    pub member: String,
    pub name: String,
    pub kind: String,
    pub state: String,
    pub revision: i64,
    pub title: String,
    pub text: String,
    pub related: Option<String>,
    #[sqlx(default)]
    pub approved_target: Option<String>,
    #[sqlx(default)]
    pub can_send: bool,
    pub approval: Option<String>,
    pub approved_by: Option<String>,
    pub receipt: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}
#[derive(Serialize, TS)]
pub struct ProjectTarget {
    pub id: String,
    pub name: String,
    pub revision: i64,
}
#[derive(Serialize, TS)]
pub struct ProjectRoom {
    pub info: ProjectSummary,
    pub enabled: bool,
    pub bot: String,
    pub members: Vec<ProjectMember>,
    pub pending: Vec<ProjectItem>,
    pub items: Vec<ProjectItem>,
    pub more: bool,
    pub delivery: bool,
    pub targets: Vec<ProjectTarget>,
    pub exchanges: Vec<exchanges::ExchangeNotice>,
    pub has_session: bool,
}
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ProjectSelection {
    #[ts(optional)]
    pub conversation_id: Option<String>,
    #[ts(optional)]
    pub seq: Option<i64>,
    #[ts(optional)]
    pub file_name: Option<String>,
    #[ts(optional)]
    pub file_text: Option<String>,
}
#[derive(Serialize, TS)]
pub struct ProjectPreview {
    pub kind: String,
    pub title: String,
    pub text: String,
    pub digest: String,
}
#[derive(Serialize, TS)]
pub struct ProjectChoice {
    pub seq: i64,
    pub author: String,
    pub summary: String,
}
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ProjectAction {
    pub action: String,
    pub revision: i64,
    pub membership: String,
    #[ts(optional)]
    pub invitee: Option<String>,
    #[ts(optional)]
    pub role: Option<String>,
    #[ts(optional)]
    pub member: Option<String>,
    #[ts(optional)]
    pub text: Option<String>,
    #[ts(optional)]
    pub item: Option<String>,
    #[ts(optional)]
    pub version: Option<i64>,
    #[ts(optional)]
    pub related: Option<String>,
    #[ts(optional)]
    pub selection: Option<ProjectSelection>,
    #[ts(optional)]
    pub digest: Option<String>,
    #[ts(optional)]
    pub target: Option<String>,
    #[ts(optional)]
    pub target_revision: Option<i64>,
}
#[derive(Serialize, TS)]
pub struct ProjectRevision {
    pub id: String,
    pub revision: i64,
}
pub struct Job {
    pub project: String,
    pub item: String,
    pub owner: String,
    pub bot_id: String,
    pub instruction: String,
    pub reference: Option<String>,
}
#[derive(sqlx::FromRow)]
struct Access {
    owner: String,
    bot_id: String,
    name: String,
    member: String,
    role: String,
    status: String,
    revision: i64,
}
impl Access {
    fn owner(&self) -> bool {
        self.role == "owner"
    }
    fn manager(&self) -> ApiResult<()> {
        if self.owner() { Ok(()) } else { Err(denied()) }
    }
    fn writer(&self) -> ApiResult<()> {
        if self.status == "active" && self.role != "observer" {
            Ok(())
        } else {
            Err(denied())
        }
    }
    fn enabled(&self, c: &Config, user: &str) -> bool {
        c.permits("project_sharing", user) && c.permits("project_sharing", &self.owner)
    }
    fn delivery(&self, c: &Config) -> bool {
        c.permits("weekly_drafts", &self.owner) && c.permits("report_delivery", &self.owner)
    }
}

fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
fn missing() -> ApiError {
    ApiError::NotFound("请在项目列表选择可访问的项目或记录".into())
}
fn denied() -> ApiError {
    ApiError::Forbidden("请按当前项目角色选择操作".into())
}
fn changed() -> ApiError {
    ApiError::Conflict("项目已更新，请核对最新版本后继续".into())
}
fn bad(reason: &str) -> ApiError {
    ApiError::BadRequest(reason.into())
}
async fn access(
    conn: &mut SqliteConnection,
    c: &Config,
    d: &Device,
    p: &str,
    invited: bool,
) -> ApiResult<Access> {
    let a:Access=sqlx::query_as(
        "SELECT p.owner,p.bot_id,m.name,m.id member,m.role,m.status,p.revision FROM projects p
         JOIN project_members m ON m.project=p.id
         JOIN users o ON o.id=p.owner AND o.disabled_at IS NULL
         JOIN users u ON u.id=m.user_id AND u.disabled_at IS NULL
         JOIN devices d ON d.user_id=u.id AND d.revoked_at IS NULL
         WHERE p.id=? AND u.id=? AND d.id=? AND d.token_hash=? AND m.status IN ('active','invited')")
        .bind(p).bind(&d.user_id).bind(&d.id).bind(&d.token_hash).fetch_optional(conn).await?.ok_or_else(missing)?;
    if !(a.status == "active" || invited) || (!a.owner() && !a.enabled(c, &d.user_id)) {
        return Err(missing());
    }
    Ok(a)
}

pub async fn history(pool: &SqlitePool, user: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects WHERE owner=?)")
        .bind(user)
        .fetch_one(pool)
        .await
}
#[derive(sqlx::FromRow)]
struct Listing {
    owner: String,
    #[sqlx(flatten)]
    info: ProjectSummary,
}
pub async fn list(pool: &SqlitePool, c: &Config, d: &Device) -> ApiResult<Vec<ProjectSummary>> {
    let rows:Vec<Listing>=sqlx::query_as(
        "SELECT p.owner,p.id,p.title,o.name owner_name,m.id membership,m.role,m.status,p.revision,p.updated_at
         FROM project_members m JOIN projects p ON p.id=m.project JOIN users o ON o.id=p.owner
         JOIN devices d ON d.user_id=m.user_id AND d.revoked_at IS NULL AND d.id=? AND d.token_hash=?
         WHERE m.user_id=? AND o.disabled_at IS NULL AND m.status IN ('active','invited') ORDER BY p.updated_at DESC")
        .bind(&d.id).bind(&d.token_hash).bind(&d.user_id).fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            (r.owner == d.user_id
                || (c.permits("project_sharing", &r.owner)
                    && c.permits("project_sharing", &d.user_id)))
            .then_some(r.info)
        })
        .collect())
}
pub async fn revision(
    pool: &SqlitePool,
    c: &Config,
    d: &Device,
    p: &str,
    membership: &str,
) -> ApiResult<i64> {
    let a = access(&mut *pool.acquire().await?, c, d, p, false).await?;
    if a.member != membership {
        return Err(missing());
    }
    Ok(a.revision)
}
pub async fn room(
    pool: &SqlitePool,
    c: &Config,
    d: &Device,
    p: &str,
    before: Option<i64>,
) -> ApiResult<ProjectRoom> {
    let mut tx = pool.begin().await?;
    let a = access(&mut tx, c, d, p, false).await?;
    let info=sqlx::query_as("SELECT p.id,p.title,o.name owner_name,m.id membership,m.role,m.status,p.revision,p.updated_at
        FROM projects p JOIN project_members m ON p.id=m.project JOIN users o ON o.id=p.owner WHERE p.id=? AND m.id=?")
        .bind(p).bind(&a.member).fetch_one(&mut *tx).await?;
    let enabled = a.enabled(c, &d.user_id);
    let bot = sqlx::query_scalar("SELECT name FROM bots WHERE user_id=? AND id=?")
        .bind(&a.owner)
        .bind(&a.bot_id)
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or_else(|| "项目助手".to_string());
    let members = sqlx::query_as(
        "SELECT id,name,role,status FROM project_members WHERE project=? AND
        (status='active' OR (? AND status='invited')) ORDER BY role='owner' DESC,rowid",
    )
    .bind(p)
    .bind(a.owner())
    .fetch_all(&mut *tx)
    .await?;
    let pending=sqlx::query_as("SELECT *,CASE WHEN ? THEN target END approved_target,
        COALESCE(state='confirmed' AND approval_device=?,0) can_send FROM project_items WHERE project=? AND state IN ('queued','running','requested','confirmed') ORDER BY seq")
        .bind(a.owner()).bind(&d.id).bind(p).fetch_all(&mut *tx).await?;
    let mut items: Vec<ProjectItem> = sqlx::query_as(
        "SELECT * FROM project_items WHERE project=? AND seq<?
        AND state NOT IN ('queued','running','requested','confirmed') ORDER BY seq DESC LIMIT 61",
    )
    .bind(p)
    .bind(before.unwrap_or(i64::MAX))
    .fetch_all(&mut *tx)
    .await?;
    let more = items.len() > 60;
    items.truncate(60);
    items.reverse();
    let delivery = enabled && a.delivery(c);
    let mut targets = vec![];
    if delivery && a.owner() {
        for link in super::reports::all::<super::reports::ReportLink>(&mut tx, &a.owner).await? {
            if link.active && link.kind == "feishu_mock" && link.bot_id == a.bot_id {
                targets.push(ProjectTarget {
                    id: link.id,
                    name: link.scope,
                    revision: link.revision,
                });
            }
        }
    }
    let has_session =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM project_sessions WHERE project=?)")
            .bind(p)
            .fetch_one(&mut *tx)
            .await?;
    let exchanges = if enabled {
        exchanges::notices(&mut tx, p).await?
    } else {
        Vec::new()
    };
    tx.commit().await?;
    Ok(ProjectRoom {
        has_session,
        exchanges,
        info,
        enabled,
        bot,
        members,
        pending,
        items,
        more,
        delivery,
        targets,
    })
}
pub async fn download(
    pool: &SqlitePool,
    c: &Config,
    d: &Device,
    p: &str,
    item: &str,
) -> ApiResult<ProjectItem> {
    let mut tx = pool.begin().await?;
    access(&mut tx, c, d, p, false).await?;
    let record = artifact(&mut tx, p, item).await?;
    tx.commit().await?;
    Ok(record)
}
async fn artifact(conn: &mut SqliteConnection, p: &str, item: &str) -> ApiResult<ProjectItem> {
    sqlx::query_as("SELECT * FROM project_items WHERE project=? AND id=? AND kind IN ('result','excerpt','file') AND state='published'")
        .bind(p).bind(item).fetch_optional(conn).await?.ok_or_else(missing)
}

pub async fn for_export(pool: &SqlitePool, user: &str) -> ApiResult<Vec<ProjectItem>> {
    Ok(sqlx::query_as("SELECT i.* FROM project_items i JOIN project_members m ON i.member=m.id AND i.project=m.project
        WHERE i.actor=? AND m.user_id=? AND m.status='active' AND i.kind IN ('message','instruction','excerpt','file') ORDER BY i.seq")
        .bind(user).bind(user).fetch_all(pool).await?)
}
