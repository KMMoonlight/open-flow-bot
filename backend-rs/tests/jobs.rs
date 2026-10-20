use std::time::Duration;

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
    token: &str,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let app = routes::app(state.clone());
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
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
async fn job_crud_and_validation() {
    let (_dir, state, token) = setup().await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "morning",
            "schedule": "every 1h",
            "prompt": "/echo hi"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(job["kind"], "interval");
    assert!(job["next_run_at"].is_string());
    let job_id = job["id"].as_str().unwrap();

    let (status, paused) = call(
        &state,
        &token,
        "PATCH",
        &format!("/v1/jobs/{job_id}"),
        Some(json!({"enabled": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(paused["enabled"], false);
    assert!(paused["next_run_at"].is_null());

    let (status, _) = call(
        &state,
        &token,
        "DELETE",
        &format!("/v1/jobs/{job_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({"name": "bad", "schedule": "whenever", "prompt": "x"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn run_job_creates_conversation_and_turn() {
    let (_dir, state, token) = setup().await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "one shot",
            "schedule": "in 1h",
            "prompt": "/echo job-ok"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let job_id = job["id"].as_str().unwrap();

    let (status, run) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/jobs/{job_id}/run"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(run["status"], "completed");
    assert_eq!(run["run"]["status"], "completed");

    let (_, conversations) = call(&state, &token, "GET", "/v1/conversations", None).await;
    let conversation = conversations
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["title"].as_str().unwrap_or("").starts_with("one shot"))
        .unwrap();
    assert!(
        conversation["last_message"]
            .as_str()
            .unwrap()
            .contains("job-ok")
    );

    let (_, fresh) = call(&state, &token, "GET", &format!("/v1/jobs/{job_id}"), None).await;
    assert_eq!(fresh["enabled"], false);
    assert!(fresh["next_run_at"].is_null());
}

#[tokio::test]
async fn job_approval_is_fail_closed() {
    let (_dir, state, token) = setup().await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "unattended",
            "schedule": "in 1h",
            "prompt": "/shell rm -rf /tmp/never"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let job_id = job["id"].as_str().unwrap();

    let (status, run) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/jobs/{job_id}/run"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(run["run"]["status"], "completed");

    let (_, approvals) = call(&state, &token, "GET", "/v1/approvals?status=pending", None).await;
    assert!(
        approvals.as_array().unwrap().is_empty(),
        "unattended job must not leave a pending approval: {approvals}"
    );

    let (_, conversations) = call(&state, &token, "GET", "/v1/conversations", None).await;
    let conversation = conversations
        .as_array()
        .unwrap()
        .iter()
        .find(|item| {
            item["title"]
                .as_str()
                .unwrap_or("")
                .starts_with("unattended")
        })
        .unwrap();
    let last = conversation["last_message"].as_str().unwrap_or_default();
    assert!(
        last.contains("cannot ask for approval") || last.contains("action blocked"),
        "expected fail-closed tool result, got: {last}"
    );
}

#[tokio::test]
async fn scheduler_tick_runs_due_job() {
    let (_dir, state, token) = setup().await;
    let (_, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "tick",
            "schedule": "every 1h",
            "prompt": "/echo tick"
        })),
    )
    .await;
    let job_id = job["id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE jobs SET next_run_at = '2000-01-01T00:00:00.000Z' WHERE id = ?")
        .bind(&job_id)
        .execute(&state.db)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    let runs = state.scheduler.tick().await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["status"], "completed");

    let (_, fresh) = call(&state, &token, "GET", &format!("/v1/jobs/{job_id}"), None).await;
    assert_eq!(fresh["last_status"], "completed");
    assert!(fresh["next_run_at"].is_string());
}

#[tokio::test]
async fn job_retries_failed_run_and_can_be_cancelled() {
    let (_dir, state, token) = setup().await;
    let (status, _) = call(
        &state,
        &token,
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"max_turn_tokens": 1000}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "retry",
            "schedule": "in 1h",
            "prompt": "x".repeat(6000),
            "max_retries": 1,
            "retry_backoff_seconds": 60
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let job_id = job["id"].as_str().unwrap();

    let (status, run) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/jobs/{job_id}/run"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(run["status"], "failed");

    let (_, fresh) = call(&state, &token, "GET", &format!("/v1/jobs/{job_id}"), None).await;
    assert_eq!(fresh["last_status"], "retrying");
    assert_eq!(fresh["retry_count"], 1);
    assert!(fresh["next_run_at"].is_string());

    let (status, cancelled) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/jobs/{job_id}/cancel"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cancelled["enabled"], false);
    assert_eq!(cancelled["last_status"], "cancelled");
}
