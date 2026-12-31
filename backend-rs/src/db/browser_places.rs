use super::{handoff, now_iso, queue};
use crate::{
    auth::Device,
    config::Config,
    error::{ApiError, ApiResult},
};
use serde::Serialize;
use sqlx::{SqliteConnection, SqlitePool};
use ts_rs::TS;

#[derive(Serialize, TS, sqlx::FromRow, Debug)]
pub struct BrowserPlace {
    pub id: String,
    pub project: String,
    pub title: String,
    pub bot: String,
    pub account: String,
    pub site: String,
    pub page: Option<String>,
    pub expires_at: String,
    pub ceiling: String,
    pub revision: String,
    pub chats: i64,
    #[serde(skip)]
    pub owner: String,
    #[serde(skip)]
    pub bot_id: String,
}
#[derive(Serialize, TS)]
pub struct BrowserPlaces {
    pub items: Vec<BrowserPlace>,
    pub selected: Option<String>,
    pub login: Option<String>,
    pub enabled: bool,
}

pub fn enabled(c: &Config, u: &str) -> bool {
    c.browser_enabled
        && c.pause_for(u)
        && ["browser_handoff", "browser_places", "project_sharing"]
            .iter()
            .all(|k| c.permits(k, u))
}
fn changed() -> ApiError {
    ApiError::Conflict("浏览器环境已更新，请重新选择。".into())
}
fn missing() -> ApiError {
    ApiError::NotFound("请选择当前账号可用的浏览器环境。".into())
}
pub fn scope(u: &str) -> String {
    format!("browser-place:{u}")
}
const LOOKUP:&str="SELECT e.*,p.id project,p.title,p.owner,b.name bot,
   (SELECT count(*) FROM browser_selections s WHERE s.place=e.id) chats
   FROM browser_places e JOIN project_members m ON m.id=e.member AND m.user_id=e.user_id
   JOIN projects p ON p.id=m.project JOIN bots b ON b.id=e.bot_id AND b.user_id=e.user_id
   JOIN users u ON u.id=e.user_id AND u.disabled_at IS NULL
   JOIN users o ON o.id=p.owner AND o.disabled_at IS NULL
   WHERE m.status='active' AND m.role IN ('owner','executor') AND e.user_id=? AND b.archived_at IS NULL AND e.expires_at>?";

pub async fn current(
    db: &SqlitePool,
    c: &Config,
    u: &str,
    cid: &str,
) -> ApiResult<Option<BrowserPlace>> {
    let row:Option<BrowserPlace>=sqlx::query_as(&format!("{LOOKUP} AND EXISTS(
     SELECT 1 FROM browser_selections s JOIN conversations v ON v.id=s.conversation_id AND v.user_id=e.user_id
      WHERE s.place=e.id AND v.bot_id=e.bot_id AND v.archived_at IS NULL AND v.id=?)"))
      .bind(u).bind(now_iso()).bind(cid).fetch_optional(db).await?;
    Ok(row.filter(|r| enabled(c, u) && c.permits("project_sharing", &r.owner)))
}
async fn selection(db: &mut SqliteConnection, u: &str, cid: &str) -> ApiResult<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT place FROM browser_selections s JOIN browser_places e ON e.id=s.place
          WHERE e.user_id=? AND s.conversation_id=? AND e.expires_at>?",
    )
    .bind(u)
    .bind(cid)
    .bind(now_iso())
    .fetch_optional(db)
    .await?)
}
pub async fn list(
    db: &SqlitePool,
    c: &Config,
    d: &Device,
    cid: Option<&str>,
) -> ApiResult<BrowserPlaces> {
    let u = &d.user_id;
    let mut tx = db.begin().await?;
    let mut selected = None;
    let mut login = None;
    let mut bot = None;
    if let Some(id) = cid {
        let chat = queue::context(&mut tx, u, id).await?.ok_or_else(missing)?;
        bot = Some(chat.bot_id);
        selected = selection(&mut tx, u, id).await?;
        login=sqlx::query_scalar("SELECT site FROM browser_logins WHERE user_id=? AND conversation_id=? AND expires_at>?").bind(u).bind(id).bind(now_iso()).fetch_optional(&mut *tx).await?;
    }
    let mut items: Vec<BrowserPlace> =
        sqlx::query_as(&format!("{LOOKUP} ORDER BY e.expires_at DESC,e.id"))
            .bind(u)
            .bind(now_iso())
            .fetch_all(&mut *tx)
            .await?;
    if let Some(bot) = bot {
        items.retain(|item| item.bot_id == bot && c.permits("project_sharing", &item.owner));
    }
    Ok(BrowserPlaces {
        items,
        selected,
        login,
        enabled: enabled(c, u),
    })
}
pub async fn check_member(
    db: &mut SqliteConnection,
    c: &Config,
    u: &str,
    member: &str,
) -> ApiResult<()> {
    let owner:Option<String>=sqlx::query_scalar("SELECT p.owner FROM project_members m JOIN projects p ON p.id=m.project
        JOIN users o ON o.id=p.owner AND o.disabled_at IS NULL WHERE m.user_id=? AND m.id=? AND m.role IN ('owner','executor') AND m.status='active'")
        .bind(u).bind(member).fetch_optional(db).await?;
    if !enabled(c, u) || !owner.is_some_and(|owner| c.permits("project_sharing", &owner)) {
        return Err(missing());
    }
    Ok(())
}
pub async fn unlink(db: &mut SqliteConnection, u: &str, cid: &str) -> ApiResult<()> {
    sqlx::query("DELETE FROM browser_selections WHERE conversation_id=? AND place IN (SELECT id FROM browser_places WHERE user_id=?)")
       .bind(cid).bind(u).execute(db).await?;
    Ok(())
}
async fn link(db: &mut SqliteConnection, cid: &str, id: &str) -> ApiResult<()> {
    sqlx::query("INSERT INTO browser_selections(conversation_id,place) VALUES(?,?)")
        .bind(cid)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}
pub struct Grant<'a> {
    pub id: &'a str,
    pub member: &'a str,
    pub account: &'a str,
    pub bot: &'a str,
    pub site: &'a str,
    pub page: Option<&'a str>,
    pub expires: &'a str,
    pub ceiling: &'a str,
}
pub async fn create(
    db: &mut SqliteConnection,
    c: &Config,
    u: &str,
    cid: &str,
    g: Grant<'_>,
) -> ApiResult<()> {
    check_member(db, c, u, g.member).await?;
    sqlx::query("INSERT INTO browser_places(id,user_id,member,bot_id,account,site,page,expires_at,ceiling,revision) VALUES(?,?,?,?,?,?,?,?,?,?)")
        .bind(g.id).bind(u).bind(g.member).bind(g.bot).bind(g.account).bind(g.site).bind(g.page).bind(g.expires).bind(g.ceiling)
        .bind(uuid::Uuid::new_v4().simple().to_string()).execute(&mut *db).await?;
    link(db, cid, g.id).await
}

#[derive(serde::Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PlaceChange {
    pub action: String,
    pub id: Option<String>,
    pub revision: Option<String>,
    pub previous: Option<String>,
    pub conversation_id: Option<String>,
}
pub async fn change(
    db: &mut SqliteConnection,
    c: &Config,
    d: &Device,
    b: &PlaceChange,
) -> ApiResult<Vec<String>> {
    let u = &d.user_id;
    let item = if let Some(id) = b.id.as_ref() {
        let row: BrowserPlace = sqlx::query_as(&format!("{LOOKUP} AND e.id=?"))
            .bind(u)
            .bind(now_iso())
            .bind(id)
            .fetch_optional(&mut *db)
            .await?
            .ok_or_else(missing)?;
        if Some(&row.revision) != b.revision.as_ref() {
            return Err(changed());
        }
        if b.action != "revoke" && (!enabled(c, u) || !c.permits("project_sharing", &row.owner)) {
            return Err(missing());
        }
        Some(row)
    } else {
        None
    };
    if b.action == "select" {
        let cid = b.conversation_id.as_deref().ok_or_else(missing)?;
        let chat = queue::context(db, u, cid).await?.ok_or_else(missing)?;
        if !chat.available || chat.active_id.is_some() || queue::has_pending(db, cid).await? {
            return Err(ApiError::Conflict(
                "当前任务和队列完成后可切换浏览器环境。".into(),
            ));
        }
        if selection(db, u, cid).await? != b.previous {
            return Err(changed());
        }
        if handoff_exists(db, u, cid).await? {
            return Err(ApiError::Conflict(
                "请先在浏览器登录中清除此对话的旧登录。".into(),
            ));
        }
        unlink(db, u, cid).await?;
        if let Some(item) = item {
            if chat.bot_id != item.bot_id {
                return Err(missing());
            }
            link(db, cid, &item.id).await?;
        }
        return Ok(vec![cid.to_string()]);
    }
    let item = item.ok_or_else(missing)?;
    if b.action == "renew" {
        let until = (item
            .expires_at
            .parse::<chrono::DateTime<chrono::Utc>>()
            .map_err(|_| changed())?
            + chrono::Duration::hours(24))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        .min(item.ceiling);
        if until <= item.expires_at {
            return Err(ApiError::Conflict("重新登录后可延长站点授权。".into()));
        }
        sqlx::query("UPDATE browser_places SET expires_at=?,revision=? WHERE id=? AND user_id=?")
            .bind(until)
            .bind(uuid::Uuid::new_v4().simple().to_string())
            .bind(&item.id)
            .bind(u)
            .execute(db)
            .await?;
        return Ok(vec![]);
    }
    if b.action == "revoke" {
        let chats =
            sqlx::query_scalar("SELECT conversation_id FROM browser_selections WHERE place=?")
                .bind(&item.id)
                .fetch_all(&mut *db)
                .await?;
        sqlx::query("DELETE FROM browser_places WHERE user_id=? AND id=?")
            .bind(u)
            .bind(&item.id)
            .execute(db)
            .await?;
        return Ok(chats);
    }
    Err(handoff::invalid())
}
async fn handoff_exists(db: &mut SqliteConnection, u: &str, cid: &str) -> ApiResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM browser_logins WHERE user_id=? AND conversation_id=? AND expires_at>?)")
       .bind(u).bind(cid).bind(now_iso()).fetch_one(db).await?)
}
