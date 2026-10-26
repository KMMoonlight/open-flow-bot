use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::config::Config;

#[derive(Debug, sqlx::FromRow)]
struct PushTarget {
    device_id: String,
    push_token: String,
    push_provider: String,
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

/// Same as [`notify_event`], but honours the user's notification preferences
/// (mute list, quiet hours, daily cap). Approvals call `notify_approval`
/// directly because they expire and must not be silenced.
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
    let targets: Vec<PushTarget> = sqlx::query_as(
        "SELECT id AS device_id, push_token, push_provider FROM devices WHERE user_id = ? AND revoked_at IS NULL AND push_token IS NOT NULL AND push_token != ''",
    )
    .bind(user_id)
    .fetch_all(db)
    .await
    .unwrap_or_default();

    let client = reqwest::Client::new();
    let mut relay_targets = vec![];
    for target in &targets {
        let provider = target.push_provider.to_ascii_lowercase();
        if provider == "webhook" {
            // A device may register a plain webhook URL as its push token.
            // That lets small deployments receive notifications without a
            // relay service.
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
                tracing::warn!(%error, device_id = %target.device_id, "device push webhook failed");
            }
            continue;
        }
        relay_targets.push(json!({
            "device_id": target.device_id,
            "provider": provider,
            "token": target.push_token,
        }));
    }

    let Some(url) = &config.push_webhook_url else {
        if !relay_targets.is_empty() {
            tracing::debug!(
                count = relay_targets.len(),
                "push targets registered but PUSH_WEBHOOK_URL is not configured"
            );
        }
        return;
    };
    let body = json!({
        "type": event_type,
        "server": config.public_base_url,
        (payload_key): payload,
        "targets": relay_targets,
    });
    if let Err(error) = client
        .post(url)
        .timeout(std::time::Duration::from_secs(5))
        .json(&body)
        .send()
        .await
    {
        tracing::warn!(%error, "push webhook failed");
    }
}
