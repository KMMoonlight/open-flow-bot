use crate::{
    auth::{Device, hash_token},
    config::Config,
    db::web_push::{self as store, WebSubscription},
    error::{ApiError, ApiResult},
    services::{
        notification_prefs::{self, Prefs},
        secrets::SecretStore,
    },
    state::AppState,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use chrono::{NaiveTime, Timelike, Utc};
use reqwest::Url;
use ring::{
    rand::SystemRandom,
    signature::{self, EcdsaKeyPair, KeyPair},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;
use ts_rs::TS;

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct WebPushChange {
    pub action: String,
    pub revision: Option<String>,
    pub endpoint: Option<String>,
    pub quiet_from: Option<String>,
    pub quiet_to: Option<String>,
    pub timezone: Option<String>,
}
#[derive(Serialize, TS)]
pub struct WebPushView {
    pub application_key: Option<String>,
    pub subscription: Option<WebSubscription>,
}
fn scope(u: &str) -> String {
    format!("web-sub:{u}")
}
fn invalid() -> ApiError {
    ApiError::BadRequest("请核对当前设备的浏览器订阅与免打扰时间".into())
}
fn unavailable() -> ApiError {
    ApiError::ServiceUnavailable("请配置浏览器推送服务和凭证库".into())
}
fn subject(c: &Config) -> Option<&str> {
    let v = c
        .web_push_subject
        .as_deref()
        .or(c.public_base_url.as_deref())?;
    let url = Url::parse(v).ok()?;
    ((url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
        || (url.scheme() == "mailto" && url.path().contains('@')))
    .then_some(v)
}
fn endpoint(raw: &str) -> ApiResult<Url> {
    let e = Url::parse(raw).map_err(|_| invalid())?;
    if raw.len() > 4096
        || !e.username().is_empty()
        || e.password().is_some()
        || e.fragment().is_some()
        || e.path().len() < 8
    {
        return Err(invalid());
    }
    #[cfg(debug_assertions)]
    if let Ok(test) = std::env::var("WEB_PUSH_TEST_ORIGIN") {
        if e.scheme() == "http"
            && e.host_str() == Some("127.0.0.1")
            && e.origin().ascii_serialization() == test
            && e.path().starts_with("/push-test/")
        {
            return Ok(e);
        }
    }
    let host = e.host_str().ok_or_else(invalid)?;
    if e.scheme() != "https"
        || e.port().is_some()
        || !(matches!(
            host,
            "fcm.googleapis.com" | "updates.push.services.mozilla.com" | "web.push.apple.com"
        ) || host.ends_with(".push.services.mozilla.com")
            || host.ends_with(".push.apple.com")
            || host.ends_with(".notify.windows.com"))
    {
        return Err(invalid());
    }
    Ok(e)
}
fn hm(v: &str) -> ApiResult<(u32, u32)> {
    let t = NaiveTime::parse_from_str(v, "%H:%M").map_err(|_| invalid())?;
    Ok((t.hour(), t.minute()))
}
fn quiet(from: Option<&str>, to: Option<&str>, tz: Option<&str>) -> ApiResult<Prefs> {
    if from.is_some() != to.is_some() || from.is_some() && from == to {
        return Err(invalid());
    }
    Ok(Prefs {
        timezone: tz.unwrap_or("UTC").parse().map_err(|_| invalid())?,
        quiet_start: from.map(hm).transpose()?,
        quiet_end: to.map(hm).transpose()?,
        ..Prefs::default()
    })
}
async fn signing_key(store: &SecretStore) -> ApiResult<EcdsaKeyPair> {
    static KEY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = KEY.lock().await;
    let rng = SystemRandom::new();
    let alg = &signature::ECDSA_P256_SHA256_FIXED_SIGNING;
    let bytes = if let Some(raw) = store
        .get("web-push:server", "vapid")
        .await
        .map_err(|_| unavailable())?
    {
        B64.decode(raw).map_err(|_| unavailable())?
    } else {
        let key = EcdsaKeyPair::generate_pkcs8(alg, &rng).map_err(|_| unavailable())?;
        store
            .put("web-push:server", "vapid", &B64.encode(key.as_ref()))
            .await
            .map_err(|_| unavailable())?;
        key.as_ref().to_vec()
    };
    EcdsaKeyPair::from_pkcs8(alg, &bytes, &rng).map_err(|_| unavailable())
}
fn authorization(key: &EcdsaKeyPair, site: &Url, subject: &str) -> ApiResult<String> {
    let audience = site.origin().ascii_serialization();
    let header = B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
    let payload = B64.encode(
        json!({"aud":audience,"sub":subject,"exp":Utc::now().timestamp()+3600}).to_string(),
    );
    let token = format!("{header}.{payload}");
    let sig = key
        .sign(&SystemRandom::new(), token.as_bytes())
        .map_err(|_| unavailable())?;
    Ok(format!(
        "vapid t={token}.{}, k={}",
        B64.encode(sig.as_ref()),
        B64.encode(key.public_key().as_ref())
    ))
}
pub async fn view(s: &AppState, d: &Device) -> ApiResult<WebPushView> {
    let subscription = store::active(&s.db, &d.user_id)
        .await?
        .into_iter()
        .find(|r| r.device_id == d.id);
    let application_key =
        if s.config.permits("web_push", &d.user_id) && subject(&s.config).is_some() {
            Some(B64.encode(signing_key(&s.secrets).await?.public_key().as_ref()))
        } else {
            None
        };
    Ok(WebPushView {
        subscription,
        application_key,
    })
}
pub async fn change(s: &AppState, d: &Device, body: WebPushChange) -> ApiResult<WebPushView> {
    if body.action != "disable" {
        if !s.config.permits("web_push", &d.user_id) || subject(&s.config).is_none() {
            return Err(ApiError::Forbidden("浏览器推送由管理员开启".into()));
        }
        quiet(
            body.quiet_from.as_deref(),
            body.quiet_to.as_deref(),
            body.timezone.as_deref(),
        )?;
    }
    let site = match body.action.as_str() {
        "enable" => Some(endpoint(body.endpoint.as_deref().ok_or_else(invalid)?)?.to_string()),
        "quiet" | "disable" => None,
        _ => return Err(invalid()),
    };
    let mut tx = s.db.begin_with("BEGIN IMMEDIATE").await?;
    let hash = site.as_deref().map(hash_token);
    store::change(&mut tx, d, &body, hash.as_deref()).await?;
    if let Some(site) = site {
        s.secrets
            .put_in(&mut *tx, &scope(&d.user_id), &d.id, &site)
            .await
            .map_err(|_| unavailable())?;
    }
    super::audit::record_scoped(
        &mut *tx,
        Some(&d.id),
        Some(&d.user_id),
        None,
        "web_push.settings",
        Some(&d.id),
        json!({"action":body.action}),
    )
    .await?;
    tx.commit().await?;
    view(s, d).await
}

pub async fn deliver(
    c: &Config,
    pool: &SqlitePool,
    u: &str,
    event: &str,
    notice: Option<&str>,
) -> ApiResult<()> {
    if !c.permits("web_push", u)
        || !matches!(
            event,
            "turn.completed" | "turn.failed" | "approval.requested"
        )
    {
        return Ok(());
    }
    let Some(subject) = subject(c) else {
        return Ok(());
    };
    let prefs = notification_prefs::load(pool, u).await?;
    if !prefs.push_enabled || prefs.is_muted(event) || prefs.in_quiet_hours(Utc::now()) {
        return Ok(());
    }
    if event == "turn.completed" {
        let Some(id) = notice else { return Ok(()) };
        if crate::db::notifications::is_chat_result(pool, u, id).await?
            || crate::db::activity::present(pool, u).await?
        {
            return Ok(());
        }
    }
    let secrets = SecretStore::new(
        pool.clone(),
        c.secrets_key.as_deref(),
        c.secrets_key_previous.as_deref(),
    );
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .map_err(|_| unavailable())?;
    for row in store::active(pool, u).await? {
        if quiet(
            row.quiet_from.as_deref(),
            row.quiet_to.as_deref(),
            Some(&row.timezone),
        )?
        .in_quiet_hours(Utc::now())
        {
            continue;
        }
        let Ok(Some(raw)) = secrets.get(&scope(u), &row.device_id).await else {
            continue;
        };
        let Ok(url) = endpoint(&raw) else { continue };
        let token = authorization(&signing_key(&secrets).await?, &url, subject)?;
        if !store::valid(pool, &row, u).await? {
            continue;
        }
        if let Some(id) = notice
            && !crate::db::activity::reserve(pool, &row, id).await?
        {
            continue;
        }
        let res = client
            .post(url)
            .header("TTL", "60")
            .header("Urgency", "normal")
            .header("Authorization", token)
            .body(Vec::new())
            .send()
            .await;
        let status = match res.map(|r| r.status().as_u16()) {
            Ok(201 | 202) => "accepted",
            Ok(404 | 410) => "expired",
            _ => "retry",
        };
        if status != "accepted"
            && let Some(id) = notice
        {
            crate::db::activity::drop_notice(pool, &row, id).await?;
        }
        store::receipt(pool, &row, status).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subscription_urls_and_quiet_hours() {
        for bad in [
            "https://example.org/sub/123",
            "https://fcm.googleapis.com.demo.invalid/x/y/a/b/",
            "https://name@web.push.apple.com/123456789",
            "https://127.0.0.1/local/address",
        ] {
            assert!(endpoint(bad).is_err());
        }
        assert!(endpoint("https://fcm.googleapis.com/fcm/send/abc").is_ok());
        assert!(
            quiet(Some("23:00"), Some("02:00"), Some("Asia/Shanghai"))
                .unwrap()
                .in_quiet_hours("2025-08-02T17:30:00Z".parse().unwrap())
        );
        assert!(quiet(Some("20:00"), None, None).is_err());
    }
}
