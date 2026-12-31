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

async fn conversation(state: &AppState, token: &str) -> Value {
    let (status, value) = call(
        state,
        token,
        "POST",
        "/v1/conversations",
        Some(json!({"title": "heartbeat"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{value}");
    value
}

async fn force_due(state: &AppState, conversation_id: &str) {
    sqlx::query(
        "UPDATE jobs SET next_run_at = '2000-01-01T00:00:00.000Z' WHERE conversation_id = ?",
    )
    .bind(conversation_id)
    .execute(&state.db)
    .await
    .unwrap();
}

async fn turn_count(state: &AppState, conversation_id: &str, origin: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM turns WHERE conversation_id = ? AND origin = ?")
        .bind(conversation_id)
        .bind(origin)
        .fetch_one(&state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn heartbeat_crud_validation_and_conversation_cleanup() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    let id = conversation["id"].as_str().unwrap();
    let uri = format!("/v1/conversations/{id}/heartbeat");

    let (status, body) = call(&state, &token, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, body) = call(
        &state,
        &token,
        "PUT",
        &uri,
        Some(json!({"prompt": "check", "interval_seconds": 30})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, body) = call(
        &state,
        &token,
        "PUT",
        &uri,
        Some(json!({"prompt": "   ", "interval_seconds": 60})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, created) = call(
        &state,
        &token,
        "PUT",
        &uri,
        Some(json!({"prompt": "check inbox", "interval_seconds": 60})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["prompt"], "check inbox");
    assert_eq!(created["interval_seconds"], 60);
    assert_eq!(created["enabled"], true);
    assert_eq!(created["paused"], false);
    assert!(created["next_run_at"].is_string());
    assert!(created["last_run_at"].is_null());

    let (status, fetched) = call(&state, &token, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::OK, "{fetched}");
    assert_eq!(fetched["conversation_id"], id);

    let (status, paused) = call(&state, &token, "POST", &format!("{uri}/pause"), None).await;
    assert_eq!(status, StatusCode::OK, "{paused}");
    assert_eq!(paused["enabled"], false);
    assert_eq!(paused["paused"], true);

    let (status, resumed) = call(&state, &token, "POST", &format!("{uri}/resume"), None).await;
    assert_eq!(status, StatusCode::OK, "{resumed}");
    assert_eq!(resumed["enabled"], true);
    assert_eq!(resumed["interval_seconds"], 60);

    let (status, updated) = call(
        &state,
        &token,
        "PUT",
        &uri,
        Some(json!({"prompt": "check email", "interval_seconds": 120})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["interval_seconds"], 120);
    assert_eq!(updated["prompt"], "check email");

    let (status, body) = call(
        &state,
        &token,
        "DELETE",
        &format!("/v1/conversations/{id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let remaining: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_heartbeats WHERE conversation_id = ?",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(remaining, 0);

    let (status, _) = call(&state, &token, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn scheduler_fires_heartbeat_once_and_coalesces_missed_ticks() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    let id = conversation["id"].as_str().unwrap();
    let uri = format!("/v1/conversations/{id}/heartbeat");
    let (status, _) = call(
        &state,
        &token,
        "PUT",
        &uri,
        Some(json!({"prompt": "/echo heartbeat check", "interval_seconds": 60})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    force_due(&state, id).await;
    let runs = state.scheduler.tick().await.unwrap();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["kind"], "heartbeat");
    assert_eq!(runs[0]["status"], "completed");
    assert_eq!(turn_count(&state, id, "heartbeat").await, 1);

    let content: String = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'user' ORDER BY seq DESC LIMIT 1",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(content, "/echo heartbeat check");
    let reply: String = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'assistant' ORDER BY seq DESC LIMIT 1",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(reply, "heartbeat check");

    let (_, heartbeat) = call(&state, &token, "GET", &uri, None).await;
    assert!(heartbeat["last_run_at"].is_string());
    let next = chrono::DateTime::parse_from_rfc3339(heartbeat["next_run_at"].as_str().unwrap())
        .unwrap()
        .with_timezone(&chrono::Utc);
    assert!(
        next > chrono::Utc::now(),
        "next run should be in the future: {}",
        heartbeat["next_run_at"]
    );

    let runs = state.scheduler.tick().await.unwrap();
    assert!(runs.is_empty(), "{runs:?}");
    assert_eq!(turn_count(&state, id, "heartbeat").await, 1);
}

#[tokio::test]
async fn heartbeat_prompt_expands_context_references() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    let id = conversation["id"].as_str().unwrap();
    let uri = format!("/v1/conversations/{id}/heartbeat");
    let (status, _) = call(
        &state,
        &token,
        "PUT",
        &uri,
        Some(json!({"prompt": "@notes.md summarize", "interval_seconds": 60})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    force_due(&state, id).await;

    let runs = state.scheduler.tick().await.unwrap();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["status"], "completed");

    let content: String = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'user' ORDER BY seq DESC LIMIT 1",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert!(content.starts_with("@notes.md summarize"), "{content}");
    assert!(content.contains("<context-references"), "{content}");
    assert!(content.contains("target=\"notes.md\""), "{content}");
}

#[tokio::test]
async fn heartbeat_waits_for_an_idle_conversation() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    let id = conversation["id"].as_str().unwrap();
    let user_id = conversation["user_id"].as_str().unwrap();
    let bot_id = conversation["bot_id"].as_str().unwrap();
    let uri = format!("/v1/conversations/{id}/heartbeat");
    let (status, _) = call(
        &state,
        &token,
        "PUT",
        &uri,
        Some(json!({"prompt": "/echo later", "interval_seconds": 60})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    force_due(&state, id).await;

    sqlx::query(
        "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, client_msg_id, origin, created_at) VALUES('busy', ?, ?, ?, 'queued', 'busy', 'interactive', '2000-01-01T00:00:00.000Z')",
    )
    .bind(id)
    .bind(user_id)
    .bind(bot_id)
    .execute(&state.db)
    .await
    .unwrap();

    let runs = state.scheduler.tick().await.unwrap();
    assert!(
        runs.is_empty(),
        "busy conversation must not be interrupted: {runs:?}"
    );
    assert_eq!(turn_count(&state, id, "heartbeat").await, 0);
    let (_, heartbeat) = call(&state, &token, "GET", &uri, None).await;
    assert_eq!(heartbeat["next_run_at"], "2000-01-01T00:00:00.000Z");

    sqlx::query("UPDATE turns SET status = 'interrupted', finished_at = '2000-01-01T00:00:00.000Z' WHERE id = 'busy'")
        .execute(&state.db)
        .await
        .unwrap();
    let runs = state.scheduler.tick().await.unwrap();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["kind"], "heartbeat");
    assert_eq!(turn_count(&state, id, "heartbeat").await, 1);
}

#[tokio::test]
async fn scheduler_pause_holds_heartbeats_until_resumed() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    let id = conversation["id"].as_str().unwrap();
    let uri = format!("/v1/conversations/{id}/heartbeat");
    let (status, _) = call(
        &state,
        &token,
        "PUT",
        &uri,
        Some(json!({"prompt": "/echo paused", "interval_seconds": 60})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    force_due(&state, id).await;

    let (status, _) = call(
        &state,
        &token,
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"scheduler_paused": true}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let runs = state.scheduler.tick().await.unwrap();
    assert!(runs.is_empty(), "paused scheduler must not fire: {runs:?}");
    let (_, heartbeat) = call(&state, &token, "GET", &uri, None).await;
    assert_eq!(heartbeat["next_run_at"], "2000-01-01T00:00:00.000Z");

    let (status, _) = call(
        &state,
        &token,
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"scheduler_paused": false}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let runs = state.scheduler.tick().await.unwrap();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["kind"], "heartbeat");
}

#[tokio::test]
async fn heartbeat_turns_are_unattended_and_cannot_prompt_for_approval() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    let id = conversation["id"].as_str().unwrap();
    let uri = format!("/v1/conversations/{id}/heartbeat");
    let (status, _) = call(
        &state,
        &token,
        "PUT",
        &uri,
        Some(json!({"prompt": "/shell rm -rf old-build", "interval_seconds": 60})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    force_due(&state, id).await;

    let runs = state.scheduler.tick().await.unwrap();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["status"], "completed");

    let turn: (String, String) = sqlx::query_as(
        "SELECT id, status FROM turns WHERE conversation_id = ? AND origin = 'heartbeat'",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(turn.1, "completed");
    let tool_result: String = sqlx::query_scalar(
        "SELECT content FROM messages WHERE turn_id = ? AND role = 'tool' ORDER BY seq DESC LIMIT 1",
    )
    .bind(&turn.0)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert!(
        tool_result.contains("cannot ask for approval"),
        "heartbeat approval must fail closed: {tool_result}"
    );
    let approvals: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM approvals WHERE turn_id = ?")
        .bind(&turn.0)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(approvals, 0);
}

#[tokio::test]
async fn idle_jobs_use_the_existing_scheduler_and_job_history() {
    let (_dir, state, token) = setup().await;
    let chat = conversation(&state, &token).await;
    let id = chat["id"].as_str().unwrap();
    let mut body = json!({"prompt":"/echo idle","name":"空闲检查","schedule":"every 2m","idle_only":true,"enabled":true,"catch_up_max":4});
    assert_eq!(
        call(&state, &token, "POST", "/v1/jobs", Some(body.clone()))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    body["conversation_id"] = id.into();
    let (status, job) = call(&state, &token, "POST", "/v1/jobs", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{job:?}");
    assert_eq!(job["idle_only"], true);
    assert_eq!(job["catch_up_max"], 0);
    let uri = format!("/v1/jobs/{}", job["id"].as_str().unwrap());
    let (status, _) = call(
        &state,
        &token,
        "PATCH",
        &uri,
        Some(json!({"command":"echo xx"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    force_due(&state, id).await;
    let (one, two) = tokio::join!(state.scheduler.tick(), state.scheduler.tick());
    assert_eq!(one.unwrap().len() + two.unwrap().len(), 1);
    assert_eq!(turn_count(&state, id, "job").await, 1);
    let (status, runs) = call(&state, &token, "GET", &format!("{uri}/runs"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(runs.as_array().unwrap().len(), 1);
    assert_eq!(runs[0]["status"], "completed");
    assert!(state.scheduler.tick().await.unwrap().is_empty());
    let (status, _) = call(
        &state,
        &token,
        "DELETE",
        &format!("/v1/conversations/{id}"),
        None,
    )
    .await;
    assert!(status.is_success());
    assert_eq!(
        call(&state, &token, "GET", &uri, None).await.0,
        StatusCode::NOT_FOUND
    );
}
