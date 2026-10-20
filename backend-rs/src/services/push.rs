use serde_json::{Value, json};

use crate::config::Config;

pub async fn notify_approval(config: &Config, payload: Value) {
    let Some(url) = &config.push_webhook_url else {
        return;
    };
    let client = reqwest::Client::new();
    let body = json!({
        "type": "approval.requested",
        "server": config.public_base_url,
        "approval": payload,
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
