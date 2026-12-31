use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::config::Config;

#[derive(Debug, sqlx::FromRow)]
struct PushTarget {
    device_id: String,
    push_token: String,
}

pub async fn notify_approval(config: &Config, db: &SqlitePool, user_id: &str, payload: Value) {
    notify(
        config,
        db,
        user_id,
        "approval.requested",
        "approval",
        payload,
    )
    .await;
}

pub async fn notify_event(
    config: &Config,
    db: &SqlitePool,
    user_id: &str,
    event_type: &str,
    payload: Value,
) {
    notify(config, db, user_id, event_type, "event", payload).await;
}

pub async fn notify_event_if_allowed(
    config: &Config,
    db: &SqlitePool,
    user_id: &str,
    event_type: &str,
    payload: Value,
) {
    if !crate::services::notification_prefs::push_allowed(db, user_id, event_type).await {
        return;
    }
    notify_event(config, db, user_id, event_type, payload).await;
}

async fn notify(
    config: &Config,
    db: &SqlitePool,
    user_id: &str,
    event_type: &str,
    payload_key: &str,
    payload: Value,
) {
    if config.permits("web_push", user_id) {
        let (c, pool, u, event) = (
            config.clone(),
            db.clone(),
            user_id.to_string(),
            event_type.to_string(),
        );
        let notice = payload
            .get("notification_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        tokio::spawn(async move {
            let _ = super::web_push::deliver(&c, &pool, &u, &event, notice.as_deref()).await;
        });
    }
    let targets: Vec<PushTarget> = sqlx::query_as(
        "SELECT id AS device_id, push_token FROM devices WHERE user_id = ? AND revoked_at IS NULL AND lower(push_provider) = 'webhook' AND push_token IS NOT NULL AND push_token != ''",
    )
    .bind(user_id)
    .fetch_all(db)
    .await
    .unwrap_or_default();

    let client = reqwest::Client::new();
    for target in &targets {
        if !crate::db::account_limits::connected(db, user_id, &target.device_id).await {
            continue;
        }
        let body = json!({
            "type": event_type,
            "server": config.public_base_url,
            "device_id": target.device_id,
            (payload_key): payload.clone(),
        });
        if let Err(error) = client
            .post(&target.push_token)
            .timeout(std::time::Duration::from_secs(5))
            .json(&body)
            .send()
            .await
        {
            tracing::warn!(timeout=error.is_timeout(), device_id = %target.device_id, "device push webhook failed");
        }
    }

    if !crate::db::account_limits::active(db, user_id)
        .await
        .unwrap_or(false)
    {
        return;
    }
    let Some(url) = &config.push_webhook_url else {
        return;
    };
    let body = json!({
        "type": event_type,
        "server": config.public_base_url,
        (payload_key): payload,
        "targets": [],
    });
    if let Err(error) = client
        .post(url)
        .timeout(std::time::Duration::from_secs(5))
        .json(&body)
        .send()
        .await
    {
        tracing::warn!(timeout = error.is_timeout(), "push webhook failed");
    }
}
