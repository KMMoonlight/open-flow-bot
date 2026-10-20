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
async fn skill_crud() {
    let (_dir, state, token) = setup().await;
    let (status, created) = call(
        &state,
        &token,
        "POST",
        "/v1/skills",
        Some(json!({
            "name": "weekly-report",
            "description": "Build the weekly report",
            "content": "1. Pull data\n2. Summarize\n3. Post"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["name"], "weekly-report");

    let (status, listing) = call(&state, &token, "GET", "/v1/skills", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listing[0]["description"], "Build the weekly report");

    let (status, skill) = call(&state, &token, "GET", "/v1/skills/weekly-report", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(skill["content"].as_str().unwrap().contains("Pull data"));

    let (status, _) = call(&state, &token, "DELETE", "/v1/skills/weekly-report", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&state, &token, "GET", "/v1/skills/weekly-report", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn invalid_skill_name_is_rejected() {
    let (_dir, state, token) = setup().await;
    let (status, _) = call(
        &state,
        &token,
        "POST",
        "/v1/skills",
        Some(json!({"name": "../escape", "content": "x"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn job_attaches_skill_context() {
    let (_dir, state, token) = setup().await;
    call(
        &state,
        &token,
        "POST",
        "/v1/skills",
        Some(json!({
            "name": "briefing",
            "description": "Daily briefing format",
            "content": "Always include three bullet points."
        })),
    )
    .await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "brief",
            "schedule": "in 1h",
            "prompt": "/echo run",
            "skills": ["briefing"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let job_id = job["id"].as_str().unwrap();
    let (status, _) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/jobs/{job_id}/run"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, conversations) = call(&state, &token, "GET", "/v1/conversations", None).await;
    let conversation = conversations
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["title"].as_str().unwrap_or("").starts_with("brief"))
        .unwrap();
    let (_, messages) = call(
        &state,
        &token,
        "GET",
        &format!(
            "/v1/conversations/{}/messages",
            conversation["id"].as_str().unwrap()
        ),
        None,
    )
    .await;
    assert!(
        messages["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Always include three bullet points.")
    );
}
