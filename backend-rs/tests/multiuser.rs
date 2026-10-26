use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::config::Config;
use personal_agent_backend::routes;
use personal_agent_backend::services::pairing::create_pairing_code_for_user;
use personal_agent_backend::services::users;
use personal_agent_backend::state::{AppState, build_state};

async fn setup() -> (TempDir, AppState, String, String) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    config.pair_rate_limit = 100;
    let state = build_state(config).await.unwrap();
    let alice = users::create_user(&state.db, "Alice", Some("alice@example.com"))
        .await
        .unwrap();
    let bob = users::create_user(&state.db, "Bob", Some("bob@example.com"))
        .await
        .unwrap();
    users::set_role(&state.db, &alice.id, "admin")
        .await
        .unwrap();
    let alice_token = pair(&state, &alice.id, "alice-device").await;
    let bob_token = pair(&state, &bob.id, "bob-device").await;
    (dir, state, alice_token, bob_token)
}

async fn pair(state: &AppState, user_id: &str, device_name: &str) -> String {
    let code = create_pairing_code_for_user(&state.db, user_id, 10)
        .await
        .unwrap();
    let app = routes::app(state.clone());
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/pair")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"code": code, "device_name": device_name, "platform": "macos"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    body_json(response).await["token"]
        .as_str()
        .unwrap()
        .to_string()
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
                .body(Body::from(
                    body.map(|value| value.to_string()).unwrap_or_default(),
                ))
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

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn bots_are_scoped_to_their_owner() {
    let (_dir, state, alice, bob) = setup().await;

    let (status, bot) = call(
        &state,
        &alice,
        "POST",
        "/v1/bots",
        Some(json!({"name": "Alice Bot", "description": "research"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let bot_id = bot["id"].as_str().unwrap();

    let (_, alice_bots) = call(&state, &alice, "GET", "/v1/bots", None).await;
    assert!(
        alice_bots
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == bot_id)
    );

    let (status, _) = call(&state, &bob, "GET", &format!("/v1/bots/{bot_id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &state,
        &bob,
        "PATCH",
        &format!("/v1/bots/{bot_id}"),
        Some(json!({"name": "stolen"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn conversations_and_sync_are_isolated_between_users() {
    let (_dir, state, alice, bob) = setup().await;

    let (_, bot) = call(
        &state,
        &alice,
        "POST",
        "/v1/bots",
        Some(json!({"name": "Alice Bot"})),
    )
    .await;
    let bot_id = bot["id"].as_str().unwrap();
    let (status, conversation) = call(
        &state,
        &alice,
        "POST",
        "/v1/conversations",
        Some(json!({"bot_id": bot_id, "title": "Alice private"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let conversation_id = conversation["id"].as_str().unwrap();

    let (status, _) = call(
        &state,
        &alice,
        "POST",
        &format!("/v1/conversations/{conversation_id}/turns"),
        Some(json!({"text": "/echo alice-secret", "client_msg_id": "a1"})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let (status, _) = call(
        &state,
        &bob,
        "GET",
        &format!("/v1/conversations/{conversation_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &state,
        &bob,
        "GET",
        &format!("/v1/conversations/{conversation_id}/messages"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, bob_conversations) = call(&state, &bob, "GET", "/v1/conversations", None).await;
    assert!(bob_conversations.as_array().unwrap().is_empty());

    let (_, bob_sync) = call(&state, &bob, "GET", "/v1/sync?since_seq=0", None).await;
    assert!(bob_sync["conversations"].as_array().unwrap().is_empty());
    assert!(bob_sync["messages"].as_array().unwrap().is_empty());
    assert!(bob_sync["turns"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn files_are_scoped_to_their_owner() {
    let (_dir, state, alice, bob) = setup().await;
    let boundary = "BOUNDARY";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"alice.txt\"\r\nContent-Type: text/plain\r\n\r\nalice-only\r\n--{boundary}--\r\n"
    );
    let app = routes::app(state.clone());
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/files")
                .header("authorization", format!("Bearer {alice}"))
                .header(
                    "content-type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let file = body_json(response).await;
    let file_id = file["id"].as_str().unwrap();

    let (status, _) = call(&state, &bob, "GET", &format!("/v1/files/{file_id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, bob_files) = call(&state, &bob, "GET", "/v1/files", None).await;
    assert!(bob_files.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn settings_are_per_user() {
    let (_dir, state, alice, bob) = setup().await;
    let (status, _) = call(
        &state,
        &alice,
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"max_steps": 7}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, alice_settings) = call(&state, &alice, "GET", "/v1/settings", None).await;
    let (_, bob_settings) = call(&state, &bob, "GET", "/v1/settings", None).await;
    assert_eq!(alice_settings["max_steps"], 7);
    assert_eq!(bob_settings["max_steps"], 20);
}

#[tokio::test]
async fn instance_configuration_requires_an_admin() {
    let (_dir, state, alice, bob) = setup().await;

    let (_, me) = call(&state, &alice, "GET", "/v1/me", None).await;
    assert_eq!(me["user"]["role"], "admin");
    let (_, me) = call(&state, &bob, "GET", "/v1/me", None).await;
    assert_eq!(me["user"]["role"], "user");

    let (status, _) = call(&state, &bob, "GET", "/v1/config", None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &state,
        &bob,
        "PUT",
        "/v1/config",
        Some(json!({"values": {}})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&state, &bob, "GET", "/v1/providers", None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &state,
        &bob,
        "PUT",
        "/v1/model-profiles",
        Some(json!({"provider": "mock", "model": "mock-1"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &state,
        &bob,
        "POST",
        "/v1/providers",
        Some(json!({"name": "evil", "kind": "custom", "model": "x", "base_url": "https://example.com"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = call(&state, &alice, "GET", "/v1/config", None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&state, &alice, "GET", "/v1/providers", None).await;
    assert_eq!(status, StatusCode::OK);
}
