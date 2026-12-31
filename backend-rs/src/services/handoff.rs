use crate::{
    agent::{
        policy::tool_permitted,
        tools::{ToolCallContext, ToolContext},
    },
    auth::{Device, hash_token},
    db::{self, browser_places as places, handoff as store, status::TurnStatus},
    error::{ApiError, ApiResult},
    services::{audit, secrets::SecretStore, settings},
    state::AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use ts_rs::TS;

static SWITCH: Mutex<()> = Mutex::const_new(());

#[derive(Default)]
pub(crate) struct LiveControl(Mutex<std::collections::HashMap<String, Holder>>);

struct Holder {
    user: String,
    device: String,
    until: i64,
}

impl LiveControl {
    pub(crate) async fn occupied(&self, d: &Device) -> Vec<String> {
        let now = chrono::Utc::now().timestamp_millis();
        let mut live = self.0.lock().await;
        live.retain(|_, holder| holder.until > now);
        live.iter()
            .filter(|(_, h)| h.user == d.user_id && h.device != d.id)
            .map(|(turn, _)| turn.clone())
            .collect()
    }

    async fn observe(&self, turn: &str, d: &Device, response: &BrowserView) {
        let mut live = self.0.lock().await;
        match (response.role.as_str(), response.until) {
            ("manual" | "review", Some(until)) => {
                let now = chrono::Utc::now().timestamp_millis();
                live.retain(|_, holder| holder.until > now);
                live.insert(
                    turn.to_owned(),
                    Holder {
                        user: d.user_id.clone(),
                        device: d.id.clone(),
                        until,
                    },
                );
            }
            ("released" | "closed" | "paused" | "missing" | "bot", _) => {
                live.remove(turn);
            }
            _ => {}
        }
    }
}
fn scope(u: &str) -> String {
    format!("handoff:{u}")
}
fn owner(u: &str, c: &str) -> String {
    hash_token(&format!("{u}/{c}"))
}
fn unavailable() -> ApiError {
    ApiError::ServiceUnavailable("浏览器连接已中断，请重新打开预览".into())
}
fn origin(site: &str) -> Option<String> {
    let url = reqwest::Url::parse(site).ok()?;
    matches!(url.scheme(), "https" | "http").then(|| url.origin().ascii_serialization())
}
pub(crate) async fn bind(
    tools: &ToolContext,
    ctx: &ToolCallContext,
    body: &mut Value,
) -> Result<(), String> {
    let u = &ctx.user_id;
    let cid = &ctx.conversation_id;
    body["owner"] = json!(owner(u, cid));
    body["task"] = json!(ctx.turn_id);
    if store::held(&tools.db, u, &ctx.turn_id)
        .await
        .map_err(|_| "browser paused")?
    {
        return Err("browser paused".into());
    }
    if let Some(env) = places::current(&tools.db, &tools.config, u, cid)
        .await
        .map_err(|_| "browser state unavailable")?
    {
        let turn = db::turns::get_for_user(&tools.db, &ctx.turn_id, u)
            .await
            .map_err(|_| "browser state unavailable")?
            .filter(|r| {
                r.origin == "interactive"
                    && r.conversation_id == *cid
                    && r.bot_id == env.bot_id
                    && r.bot_id == ctx.bot_id
            });
        if turn.is_none() {
            return Err("use an interactive conversation for this environment".into());
        }
        body["environment"] = json!({"id":env.id,"site":env.site,"until":env.expires_at});
        if body["action"] == "open" {
            if body["url"].as_str().and_then(origin).as_ref() != Some(&env.site) {
                return Err(
                    "open the selected browser site or choose a separate environment".into(),
                );
            }
            let secrets = SecretStore::new(
                tools.db.clone(),
                tools.config.secrets_key.as_deref(),
                tools.config.secrets_key_previous.as_deref(),
            );
            let raw = secrets
                .get(&places::scope(u), &env.id)
                .await
                .map_err(|_| "browser authorization unavailable")?
                .ok_or("browser authorization expired")?;
            let cookies: Value =
                serde_json::from_str(&raw).map_err(|_| "browser authorization expired")?;
            body["saved"] = json!({"site":env.site,"cookies":cookies});
        }
        return Ok(());
    }
    if body["action"] == "open" && tools.config.permits("browser_handoff", u) {
        let site = body["url"].as_str().and_then(origin);
        if let Some(saved) = store::saved(&tools.db, u, cid)
            .await
            .map_err(|_| "browser login unavailable")?
        {
            if site.as_ref() == Some(&saved) {
                let secrets = SecretStore::new(
                    tools.db.clone(),
                    tools.config.secrets_key.as_deref(),
                    tools.config.secrets_key_previous.as_deref(),
                );
                let raw = secrets
                    .get(&scope(u), cid)
                    .await
                    .map_err(|_| "browser login unavailable")?
                    .ok_or("browser login expired")?;
                let cookies: Value =
                    serde_json::from_str(&raw).map_err(|_| "browser login expired")?;
                body["saved"] = json!({"site":saved,"cookies":cookies});
            }
        }
    }
    Ok(())
}

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BrowserOperation {
    pub operation: String,
    pub ticket: Option<String>,
    pub site: Option<String>,
    pub remember: Option<bool>,
    pub member: Option<String>,
    pub account: Option<String>,
    pub hours: Option<i64>,
    pub keep_page: Option<bool>,
    pub key: Option<String>,
    pub text: Option<String>,
    pub x: Option<i64>,
    pub y: Option<i64>,
}
#[derive(Serialize, Deserialize, TS)]
pub struct BrowserView {
    pub role: String,
    pub site: Option<String>,
    pub ticket: Option<String>,
    pub until: Option<i64>,
    pub image: Option<String>,
    pub at: Option<String>,
    pub width: Option<usize>,
    pub height: Option<usize>,
    pub count: Option<i64>,
    #[serde(default)]
    pub remembered: bool,
    pub page: Option<String>,
    pub account: Option<String>,
    pub expires_at: Option<String>,
}
pub async fn operate(
    s: &AppState,
    d: &Device,
    tid: &str,
    mut input: BrowserOperation,
) -> ApiResult<BrowserView> {
    let op = input.operation.as_str();
    let u = &d.user_id;
    let switching = matches!(op, "take" | "release" | "clear");
    let _guard = if switching {
        Some(SWITCH.lock().await)
    } else {
        None
    };
    let t = store::active(&mut *s.db.acquire().await?, d, tid).await?;
    if !matches!(
        op,
        "view"
            | "frame"
            | "take"
            | "leave"
            | "type"
            | "press"
            | "click"
            | "scroll"
            | "prepare"
            | "release"
            | "clear"
    ) || input.text.as_ref().is_some_and(|s| s.len() > 8192)
        || input.ticket.as_ref().is_some_and(|s| s.len() > 80)
        || input.site.as_ref().is_some_and(|s| s.len() > 512)
        || input.key.as_ref().is_some_and(|s| s.len() > 24)
    {
        return Err(store::invalid());
    }
    let cid = &t.conversation_id;
    let clear = op == "clear";
    if !matches!(op, "clear" | "leave") {
        if !s.config.permits("browser_handoff", u)
            || !s.config.browser_enabled
            || !s.config.pause_for(u)
        {
            return Err(ApiError::Forbidden("请使用已启用的浏览器工具".into()));
        }
        let layers = settings::load_layers(&s.db, u, &t.bot_id).await?;
        for layer in [&layers.user, &layers.merged] {
            if !tool_permitted("browser", &layer.allowed_tools, &layer.disabled_tools) {
                return Err(ApiError::Forbidden("请核对浏览器工具授权".into()));
            }
        }
    }
    if !matches!(op, "view" | "frame" | "leave" | "clear") && t.status != TurnStatus::Paused {
        return Err(store::invalid());
    }
    let env = places::current(&s.db, &s.config, u, cid).await?;
    let saved_id = env.as_ref().map(|r| r.id.as_str());
    let account = input.account.as_deref().unwrap_or_default().trim();
    let member = input.member.as_deref();
    let hours = input.hours.unwrap_or(24);
    let new_id = uuid::Uuid::new_v4().simple().to_string();
    if let Some(m) = member {
        if op != "release"
            || input.remember != Some(true)
            || account.is_empty()
            || account.chars().count() > 64
            || account.chars().any(char::is_control)
            || !matches!(hours, 1 | 8 | 24)
            || !s.secrets.enabled()
            || !input
                .site
                .as_deref()
                .is_some_and(|v| v.starts_with("https://"))
        {
            return Err(ApiError::BadRequest(
                "请核对站点、账号备注和保留时间。".into(),
            ));
        }
        places::check_member(&mut *s.db.acquire().await?, &s.config, u, m).await?;
    }
    if op == "take" {
        let site = input
            .site
            .as_deref()
            .and_then(origin)
            .ok_or_else(store::invalid)?;
        let grant = s
            .executor
            .browser(json!({"session":cid,"action":"user_handoff",
            "owner":owner(u,cid),"device":d.id,"task":tid,"operation":"authorize",
            "site":site,"ticket":input.ticket,"place":saved_id}))
            .await
            .map_err(|_| unavailable())?;
        if grant["role"] != "authorized" || Some(&site) != input.site.as_ref() {
            return Err(store::invalid());
        }
        store::hold(&s.db, d, tid, &site).await?;
    }
    let mut payload = json!({"session":cid,"action":"user_handoff","owner":owner(u,cid),"device":d.id,"task":tid,"operation":op,
        "place":saved_id,"next":member.map(|_|&new_id),"hours":hours,"site":input.site,"ticket":input.ticket,"remember":input.remember.unwrap_or(false),"key":input.key,"x":input.x,"y":input.y});
    if op == "type" {
        payload["text"] = json!(input.text.take());
    }
    let mut result = s
        .executor
        .browser(payload)
        .await
        .map_err(|_| unavailable())?;
    let cookies = result.get_mut("cookies").map(Value::take);
    let mut response: BrowserView = serde_json::from_value(result).map_err(|_| unavailable())?;
    if response.role == "unavailable" {
        return Err(unavailable());
    }
    if response.role == "invalid" {
        return Err(store::invalid());
    }
    if (response.role == "occupied" || response.role == "expired") && op != "view" && op != "leave"
    {
        return Err(store::invalid());
    }
    if switching
        && !matches!(
            (op, response.role.as_str()),
            ("take", "manual") | ("release", "released") | ("clear", "closed" | "missing")
        )
    {
        return Err(store::invalid());
    }
    if switching {
        let mut tx = s.db.begin_with("BEGIN IMMEDIATE").await?;
        let current = store::active(&mut tx, d, tid).await?;
        if current.status != TurnStatus::Paused && !clear {
            return Err(store::invalid());
        }
        if clear {
            store::forget(&mut tx, u, cid).await?;
            places::unlink(&mut tx, u, cid).await?;
            store::reset(&mut tx, u, tid).await?;
        } else if op == "release" && response.role == "released" {
            let site = response
                .site
                .as_deref()
                .and_then(origin)
                .ok_or_else(store::invalid)?;
            if Some(&site) != input.site.as_ref() {
                return Err(store::invalid());
            }
            store::forget(&mut tx, u, cid).await?;
            places::unlink(&mut tx, u, cid).await?;
            if input.remember == Some(true) && site.starts_with("https://") {
                if let Some(list) = cookies
                    .as_ref()
                    .and_then(Value::as_array)
                    .filter(|a| !a.is_empty())
                {
                    let raw = serde_json::to_string(list).map_err(|_| unavailable())?;
                    if raw.len() > 160000 {
                        return Err(store::invalid());
                    }
                    let now = chrono::Utc::now();
                    let stamp = |dt: chrono::DateTime<chrono::Utc>| {
                        dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                    };
                    let cap = list
                        .iter()
                        .filter_map(|c| c["expires"].as_f64())
                        .filter(|v| *v > 0.0)
                        .filter_map(|v| {
                            chrono::DateTime::from_timestamp_millis((v * 1000.0) as i64)
                        })
                        .fold(now + chrono::Duration::days(7), std::cmp::min);
                    let expires = stamp(cap.min(
                        now + chrono::Duration::hours(if member.is_some() { hours } else { 24 }),
                    ));
                    if cap <= now {
                        return Err(store::invalid());
                    }
                    if let Some(m) = member {
                        let page = response.page.as_deref().filter(|p| {
                            input.keep_page == Some(true)
                                && p.len() <= 512
                                && origin(p).as_ref() == Some(&site)
                        });
                        places::create(
                            &mut tx,
                            &s.config,
                            u,
                            cid,
                            places::Grant {
                                id: &new_id,
                                member: m,
                                account,
                                bot: &t.bot_id,
                                site: &site,
                                page,
                                expires: &expires,
                                ceiling: &stamp(cap),
                            },
                        )
                        .await?;
                        s.secrets
                            .put_in(&mut *tx, &places::scope(u), &new_id, &raw)
                            .await
                            .map_err(|_| unavailable())?;
                        response.account = Some(account.to_string());
                    } else {
                        s.secrets
                            .put_in(&mut *tx, &scope(u), cid, &raw)
                            .await
                            .map_err(|_| unavailable())?;
                        store::remember(&mut tx, u, cid, &site, &expires).await?;
                    }
                    response.expires_at = Some(expires);
                    response.remembered = true;
                }
            }
            store::release(&mut tx, u, tid, &site, response.count.unwrap_or_default()).await?;
        }
        audit::record_scoped(
            &mut *tx,
            Some(&d.id),
            Some(u),
            Some(&t.bot_id),
            "browser.handoff",
            Some(tid),
            json!({"action":op,"remembered":response.remembered}),
        )
        .await?;
        tx.commit().await?;
    }
    if response.image.is_some() {
        store::active(&mut *s.db.acquire().await?, d, tid).await?;
        if let Some(env) = &env {
            if places::current(&s.db, &s.config, u, cid)
                .await?
                .is_none_or(|v| v.id != env.id)
            {
                return Err(store::invalid());
            }
        }
    }
    if response.account.is_none() && op != "release" && !clear {
        response.account = env.as_ref().map(|r| r.account.clone());
        response.expires_at = env.map(|r| r.expires_at);
    }
    s.browser_control.observe(tid, d, &response).await;
    Ok(response)
}
pub async fn forget(s: &AppState, d: &Device, cid: &str) -> ApiResult<()> {
    let _guard = SWITCH.lock().await;
    let u = &d.user_id;
    let mut tx = s.db.begin_with("BEGIN IMMEDIATE").await?;
    db::queue::context(&mut tx, u, cid)
        .await?
        .ok_or_else(store::invalid)?;
    store::forget(&mut tx, u, cid).await?;
    tx.commit().await?;
    s.executor
        .browser(
            json!({"session":cid,"action":"user_handoff","owner":owner(u,cid),"operation":"clear"}),
        )
        .await
        .map_err(|_| unavailable())?;
    Ok(())
}

pub async fn change_place(s: &AppState, d: &Device, b: places::PlaceChange) -> ApiResult<()> {
    let _guard = SWITCH.lock().await;
    let mut tx = s.db.begin_with("BEGIN IMMEDIATE").await?;
    let chats = places::change(&mut tx, &s.config, d, &b).await?;
    audit::record_scoped(
        &mut *tx,
        Some(&d.id),
        Some(&d.user_id),
        None,
        "browser.environment",
        b.id.as_deref(),
        json!({"action":b.action,"chats":chats.len()}),
    )
    .await?;
    tx.commit().await?;
    for cid in chats {
        let _=s.executor.browser(json!({"session":cid,"action":"user_handoff","owner":owner(&d.user_id,&cid),"operation":"clear","if_place":b.previous.as_deref().or(b.id.as_deref())})).await;
    }
    Ok(())
}
