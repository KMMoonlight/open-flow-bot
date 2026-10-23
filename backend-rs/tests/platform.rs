use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::config::Config;
use personal_agent_backend::routes;
use personal_agent_backend::services::pairing::create_pairing_code;
use personal_agent_backend::state::{AppState, build_state};

async fn setup() -> (TempDir, AppState, String) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    config.executor_url = "http://127.0.0.1:9".into();
    let state = build_state(config).await.unwrap();
    let code = create_pairing_code(&state.db, 10).await.unwrap();
    let app = routes::app(state.clone());
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/pair")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"code": code, "device_name": "t", "platform": "macos"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    (dir, state, value["token"].as_str().unwrap().to_string())
}

async fn call(
    state: &AppState,
    token: Option<&str>,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let app = routes::app(state.clone());
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let response = app
        .oneshot(
            builder
                .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn device_push_registration() {
    let (_dir, state, token) = setup().await;
    let (status, devices) = call(&state, Some(&token), "GET", "/v1/devices", None).await;
    assert_eq!(status, StatusCode::OK);
    let device_id = devices[0]["id"].as_str().unwrap();
    let (status, result) = call(
        &state,
        Some(&token),
        "PUT",
        &format!("/v1/devices/{device_id}/push"),
        Some(json!({"token": "push-token", "provider": "fcm"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["registered"], true);
    let stored: (Option<String>, Option<String>) =
        sqlx::query_as("SELECT push_token, push_provider FROM devices WHERE id = ?")
            .bind(device_id)
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(stored.0.as_deref(), Some("push-token"));
    assert_eq!(stored.1.as_deref(), Some("fcm"));
}

#[tokio::test]
async fn webhook_triggers_turn() {
    let (_dir, state, token) = setup().await;
    let (status, hook) = call(
        &state,
        Some(&token),
        "POST",
        "/v1/webhooks",
        Some(json!({
            "name": "echo-hook",
            "prompt_template": "/echo hook-ok"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let secret = hook["secret"].as_str().unwrap();
    let (status, result) = call(
        &state,
        None,
        "POST",
        &format!("/v1/hooks/{secret}"),
        Some(json!({"text": "hello"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["status"], "accepted");
    let conversation_id = result["conversation_id"].as_str().unwrap();
    let messages: Vec<(String, String)> = sqlx::query_as(
        "SELECT role, content FROM messages WHERE conversation_id = ? ORDER BY seq ASC",
    )
    .bind(conversation_id)
    .fetch_all(&state.db)
    .await
    .unwrap();
    assert_eq!(messages[0].0, "user");
    assert!(messages[0].1.contains("hook-ok"));
    assert!(
        messages
            .iter()
            .any(|(role, content)| role == "assistant" && content == "hook-ok")
    );
}

#[tokio::test]
async fn webhook_triggers_a_scheduled_job() {
    let (_dir, state, token) = setup().await;
    let (status, job) = call(
        &state,
        Some(&token),
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "hooked",
            "schedule": "every 1h",
            "prompt": "/echo job-hook-ok"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let job_id = job["id"].as_str().unwrap();

    let (status, hook) = call(
        &state,
        Some(&token),
        "POST",
        "/v1/webhooks",
        Some(json!({"name": "job-hook", "job_id": job_id})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(hook["job_id"], job_id);
    let secret = hook["secret"].as_str().unwrap();

    let (status, result) = call(
        &state,
        None,
        "POST",
        &format!("/v1/hooks/{secret}"),
        Some(json!({"text": "go"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["status"], "accepted");
    assert_eq!(result["job_id"], job_id);
    assert_eq!(result["run"]["status"], "completed");
    let conversation_id = result["conversation_id"].as_str().unwrap();
    let messages: Vec<(String, String)> = sqlx::query_as(
        "SELECT role, content FROM messages WHERE conversation_id = ? ORDER BY seq ASC",
    )
    .bind(conversation_id)
    .fetch_all(&state.db)
    .await
    .unwrap();
    assert!(messages.iter().any(|(role, content)| role == "assistant"
        && content.starts_with("job-hook-ok")
        && content.contains("Trigger payload")
        && content.contains("\"text\": \"go\"")));
}

#[tokio::test]
async fn metrics_and_heartbeat() {
    let (_dir, state, token) = setup().await;
    let (status, metrics) = call(&state, Some(&token), "GET", "/v1/metrics", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(metrics["devices_active"].as_i64().unwrap() >= 1);
    assert!(metrics["uptime_seconds"].is_number());

    let (status, heartbeat) = call(&state, Some(&token), "GET", "/v1/heartbeat", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(heartbeat["status"], "ok");
}

#[tokio::test]
async fn paused_scheduler_rejects_webhook_job_runs_but_allows_manual_runs() {
    let (_dir, state, token) = setup().await;
    let (status, job) = call(
        &state,
        Some(&token),
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "paused-hook",
            "schedule": "every 1h",
            "prompt": "/echo paused-ok"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let job_id = job["id"].as_str().unwrap();

    let (status, hook) = call(
        &state,
        Some(&token),
        "POST",
        "/v1/webhooks",
        Some(json!({"name": "paused-hook", "job_id": job_id})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let hook_id = hook["id"].as_str().unwrap().to_string();
    let secret = hook["secret"].as_str().unwrap().to_string();

    let (status, settings) = call(
        &state,
        Some(&token),
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"scheduler_paused": true}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settings["scheduler_paused"], true);

    let (status, _) = call(
        &state,
        None,
        "POST",
        &format!("/v1/hooks/{secret}"),
        Some(json!({"text": "go"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, deliveries) = call(
        &state,
        Some(&token),
        "GET",
        &format!("/v1/webhooks/{hook_id}/deliveries"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        deliveries["deliveries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|delivery| delivery["status"] == "rejected"
                && delivery["error"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("scheduler is paused")),
        "expected a rejected delivery: {deliveries}"
    );

    // Manual runs are explicit user actions and stay available while paused.
    let (status, run) = call(
        &state,
        Some(&token),
        "POST",
        &format!("/v1/jobs/{job_id}/run"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(run["status"], "completed");
}

#[tokio::test]
async fn webhook_signature_is_required_when_enabled() {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;

    let (_dir, state, token) = setup().await;
    let (status, hook) = call(
        &state,
        Some(&token),
        "POST",
        "/v1/webhooks",
        Some(json!({
            "name": "signed-hook",
            "prompt_template": "/echo signed-ok",
            "signature_required": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let secret = hook["secret"].as_str().unwrap();

    let (status, _) = call(
        &state,
        None,
        "POST",
        &format!("/v1/hooks/{secret}"),
        Some(json!({"text": "unsigned"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let body = json!({"text": "signed"}).to_string();
    let timestamp = chrono::Utc::now().timestamp();
    let nonce = "nonce-1";
    type HmacSha256 = Hmac<Sha256>;
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{timestamp}.{nonce}.").as_bytes());
    mac.update(body.as_bytes());
    let signature = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let app = routes::app(state.clone());
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/v1/hooks/{secret}"))
                .header("content-type", "application/json")
                .header("x-webhook-timestamp", timestamp.to_string())
                .header("x-webhook-nonce", nonce)
                .header("x-webhook-signature", format!("sha256={signature}"))
                .body(Body::from(body.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/v1/hooks/{secret}"))
                .header("content-type", "application/json")
                .header("x-webhook-timestamp", timestamp.to_string())
                .header("x-webhook-nonce", nonce)
                .header("x-webhook-signature", format!("sha256={signature}"))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
