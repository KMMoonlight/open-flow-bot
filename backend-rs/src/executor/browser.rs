use std::time::Duration;

use serde_json::Value;

use super::ExecutorConfig;

pub async fn action(config: &ExecutorConfig, payload: Value) -> Result<Value, String> {
    let Some(base_url) = config.browser_url.as_deref() else {
        return Err("browser is not configured; set BROWSER_URL".into());
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(config.browser_timeout_seconds.max(1)))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .post(format!("{}/browser/action", base_url.trim_end_matches('/')))
        .header("x-browser-token", &config.browser_token)
        .json(&payload)
        .send()
        .await
        .map_err(|error| format!("browser is unreachable: {error}"))?;
    let status = response.status();
    let value: Value = response
        .json()
        .await
        .map_err(|error| format!("browser returned invalid JSON: {error}"))?;
    if !status.is_success() {
        let message = value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("browser action failed");
        return Err(format!("browser returned {status}: {message}"));
    }
    Ok(value)
}

pub async fn health(config: &ExecutorConfig) -> Option<bool> {
    let base_url = config.browser_url.as_deref()?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .ok()?;
    Some(
        client
            .get(format!("{}/health", base_url.trim_end_matches('/')))
            .send()
            .await
            .map(|response| response.status().is_success())
            .unwrap_or(false),
    )
}
