use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::{Form, State};
use axum::http::{HeaderMap, StatusCode, Uri, header::CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use chrono::{Duration as ChronoDuration, SecondsFormat, Utc};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tempfile::TempDir;
use tokio::sync::mpsc;

use personal_agent_backend::agent::providers::{Provider, ProviderRouter};
use personal_agent_backend::agent::types::{Message, ProviderEvent};
use personal_agent_backend::config::Config;
use personal_agent_backend::db;
use personal_agent_backend::services::provider_oauth::{self, ProfileInput};
use personal_agent_backend::services::secrets::SecretStore;

const OPENAI_SSE: &str =
    "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\ndata: [DONE]\n\n";
const ANTHROPIC_SSE: &str = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":3}}}\n\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"hello\"}}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":2}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

#[derive(Clone)]
struct TokenState {
    requests: Arc<Mutex<Vec<HashMap<String, String>>>>,
    counter: Arc<AtomicUsize>,
}

#[derive(Clone)]
struct ProviderState {
    requests: Arc<Mutex<Vec<HashMap<String, String>>>>,
    expected: Option<String>,
    sse: String,
}

async fn token_form(
    State(state): State<TokenState>,
    Form(form): Form<HashMap<String, String>>,
) -> Json<Value> {
    token_response(&state, form)
}

async fn token_json(State(state): State<TokenState>, Json(body): Json<Value>) -> Json<Value> {
    let form = body
        .as_object()
        .map(|object| {
            object
                .iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|value| (key.clone(), value.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    token_response(&state, form)
}

fn token_response(state: &TokenState, form: HashMap<String, String>) -> Json<Value> {
    state.requests.lock().unwrap().push(form);
    let count = state.counter.fetch_add(1, Ordering::SeqCst) + 1;
    Json(json!({
        "access_token": format!("access-{count}"),
        "refresh_token": format!("refresh-{}", count + 1),
        "expires_in": 3600,
        "token_type": "Bearer",
    }))
}

async fn provider_handler(
    State(state): State<ProviderState>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let mut captured = HashMap::new();
    for (name, value) in headers.iter() {
        if let Ok(value) = value.to_str() {
            captured.insert(name.as_str().to_string(), value.to_string());
        }
    }
    captured.insert(":path".into(), uri.path().to_string());
    let authorization = captured.get("authorization").cloned().unwrap_or_default();
    state.requests.lock().unwrap().push(captured);
    if let Some(expected) = &state.expected {
        if authorization != format!("Bearer {expected}") {
            return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
        }
    }
    ([(CONTENT_TYPE, "text/event-stream")], state.sse.clone()).into_response()
}

async fn spawn(app: Router) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    addr
}

async fn token_server() -> (std::net::SocketAddr, TokenState) {
    let state = TokenState {
        requests: Arc::new(Mutex::new(vec![])),
        counter: Arc::new(AtomicUsize::new(0)),
    };
    let app = Router::new()
        .route("/token-form", post(token_form))
        .route("/token-json", post(token_json))
        .with_state(state.clone());
    (spawn(app).await, state)
}

async fn provider_server(
    expected: Option<&str>,
    sse: &str,
) -> (std::net::SocketAddr, ProviderState) {
    let state = ProviderState {
        requests: Arc::new(Mutex::new(vec![])),
        expected: expected.map(str::to_string),
        sse: sse.to_string(),
    };
    let app = Router::new()
        .route("/chat/completions", post(provider_handler))
        .route("/messages", post(provider_handler))
        .with_state(state.clone());
    (spawn(app).await, state)
}

fn test_config(dir: &TempDir) -> Config {
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.secrets_key = Some(STANDARD.encode([9u8; 32]));
    config.allow_private_urls = true;
    config
}

fn profile(base_url: &str, token_url: &str, api_mode: &str) -> ProfileInput {
    let mut input = ProfileInput::new("acme_oauth");
    input.api_mode = api_mode.into();
    input.base_url = base_url.into();
    input.token_url = token_url.into();
    input.model = Some("test-model".into());
    input.access_token = Some("old-access".into());
    input.refresh_token = Some("refresh-1".into());
    input
}

fn past() -> String {
    (Utc::now() - ChronoDuration::minutes(5)).to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn future() -> String {
    (Utc::now() + ChronoDuration::hours(1)).to_rfc3339_opts(SecondsFormat::Millis, true)
}

async fn stream_events(provider: Arc<dyn Provider>, model: &str) -> Vec<ProviderEvent> {
    let (tx, mut rx) = mpsc::channel(32);
    provider
        .stream(vec![Message::user("hi")], vec![], model, tx)
        .await
        .unwrap();
    let mut events = vec![];
    while let Some(event) = rx.recv().await {
        let done = matches!(event, ProviderEvent::Done);
        events.push(event);
        if done {
            break;
        }
    }
    events
}

fn text_of(events: &[ProviderEvent]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            ProviderEvent::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

async fn profile_setup() -> (TempDir, Config, SqlitePool, SecretStore) {
    let dir = TempDir::new().unwrap();
    let config = test_config(&dir);
    let db = db::connect(&config).await.unwrap();
    let secrets = SecretStore::new(db.clone(), config.secrets_key.as_deref(), None);
    (dir, config, db, secrets)
}

#[tokio::test]
async fn expired_token_is_refreshed_rotated_and_reused() {
    let (_dir, config, db, secrets) = profile_setup().await;
    let (token_addr, tokens) = token_server().await;
    let (provider_addr, provider_state) = provider_server(None, OPENAI_SSE).await;
    let mut input = profile(
        &format!("http://{provider_addr}"),
        &format!("http://{token_addr}/token-form"),
        "chat",
    );
    input.expires_at = Some(past());
    let saved = provider_oauth::upsert_profile(&db, &config, &secrets, input)
        .await
        .unwrap();
    assert_eq!(saved.provider, "acme_oauth");
    assert_eq!(saved.enabled, 1);

    let config = Arc::new(config);
    let router = ProviderRouter::new(&config);
    let registered = provider_oauth::register_providers(&router, &db, &config, &secrets).await;
    assert_eq!(registered, 1);
    assert!(router.is_available("acme_oauth"));
    assert_eq!(
        router.default_model("acme_oauth").as_deref(),
        Some("test-model")
    );

    let provider = router.get("acme_oauth");
    let events = stream_events(provider.clone(), "test-model").await;
    assert_eq!(text_of(&events), "hello");

    let token_requests = tokens.requests.lock().unwrap().clone();
    assert_eq!(token_requests.len(), 1);
    assert_eq!(
        token_requests[0].get("grant_type").map(String::as_str),
        Some("refresh_token")
    );
    assert_eq!(
        token_requests[0].get("refresh_token").map(String::as_str),
        Some("refresh-1")
    );
    let provider_requests = provider_state.requests.lock().unwrap().clone();
    assert_eq!(
        provider_requests[0]
            .get("authorization")
            .map(String::as_str),
        Some("Bearer access-1")
    );
    assert_eq!(
        secrets
            .get(
                provider_oauth::SERVER_SCOPE,
                &provider_oauth::refresh_secret_name("acme_oauth"),
            )
            .await
            .unwrap()
            .as_deref(),
        Some("refresh-2"),
        "rotated refresh tokens must be persisted"
    );

    // A fresh token is reused without another token request.
    let events = stream_events(provider.clone(), "test-model").await;
    assert_eq!(text_of(&events), "hello");
    assert_eq!(tokens.requests.lock().unwrap().len(), 1);

    // Once expired again, the rotated refresh token is used.
    sqlx::query("UPDATE provider_oauth SET expires_at = ? WHERE provider = ?")
        .bind(past())
        .bind("acme_oauth")
        .execute(&db)
        .await
        .unwrap();
    let events = stream_events(provider, "test-model").await;
    assert_eq!(text_of(&events), "hello");
    let token_requests = tokens.requests.lock().unwrap().clone();
    assert_eq!(token_requests.len(), 2);
    assert_eq!(
        token_requests[1].get("refresh_token").map(String::as_str),
        Some("refresh-2")
    );
    let provider_requests = provider_state.requests.lock().unwrap().clone();
    assert_eq!(
        provider_requests[2]
            .get("authorization")
            .map(String::as_str),
        Some("Bearer access-2")
    );

    assert!(
        provider_oauth::delete_profile(&db, &secrets, "acme_oauth")
            .await
            .unwrap()
    );
    assert!(
        provider_oauth::get_profile(&db, "acme_oauth")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        secrets
            .get(
                provider_oauth::SERVER_SCOPE,
                &provider_oauth::access_secret_name("acme_oauth"),
            )
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn json_token_style_is_supported() {
    let (_dir, config, db, secrets) = profile_setup().await;
    let (token_addr, tokens) = token_server().await;
    let (provider_addr, provider_state) = provider_server(None, OPENAI_SSE).await;
    let mut input = profile(
        &format!("http://{provider_addr}"),
        &format!("http://{token_addr}/token-json"),
        "chat",
    );
    input.token_style = "json".into();
    input.expires_at = Some(past());
    provider_oauth::upsert_profile(&db, &config, &secrets, input)
        .await
        .unwrap();
    let config = Arc::new(config);
    let router = ProviderRouter::new(&config);
    provider_oauth::register_providers(&router, &db, &config, &secrets).await;

    let events = stream_events(router.get("acme_oauth"), "test-model").await;
    assert_eq!(text_of(&events), "hello");
    let requests = tokens.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].get("grant_type").map(String::as_str),
        Some("refresh_token")
    );
    assert_eq!(
        provider_state.requests.lock().unwrap()[0]
            .get("authorization")
            .map(String::as_str),
        Some("Bearer access-1")
    );
}

#[tokio::test]
async fn rejected_access_token_triggers_one_refresh_and_retry() {
    let (_dir, config, db, secrets) = profile_setup().await;
    let (token_addr, tokens) = token_server().await;
    let (provider_addr, provider_state) = provider_server(Some("access-1"), OPENAI_SSE).await;
    let mut input = profile(
        &format!("http://{provider_addr}"),
        &format!("http://{token_addr}/token-form"),
        "chat",
    );
    input.access_token = Some("stale-access".into());
    input.refresh_token = Some("refresh-old".into());
    input.expires_at = Some(future());
    provider_oauth::upsert_profile(&db, &config, &secrets, input)
        .await
        .unwrap();
    let config = Arc::new(config);
    let router = ProviderRouter::new(&config);
    provider_oauth::register_providers(&router, &db, &config, &secrets).await;

    let events = stream_events(router.get("acme_oauth"), "test-model").await;
    assert_eq!(text_of(&events), "hello");
    let provider_requests = provider_state.requests.lock().unwrap().clone();
    assert_eq!(provider_requests.len(), 2);
    assert_eq!(
        provider_requests[0]
            .get("authorization")
            .map(String::as_str),
        Some("Bearer stale-access")
    );
    assert_eq!(
        provider_requests[1]
            .get("authorization")
            .map(String::as_str),
        Some("Bearer access-1")
    );
    let token_requests = tokens.requests.lock().unwrap().clone();
    assert_eq!(token_requests.len(), 1);
    assert_eq!(
        token_requests[0].get("refresh_token").map(String::as_str),
        Some("refresh-old")
    );
}

#[tokio::test]
async fn anthropic_oauth_uses_bearer_auth_and_beta_header() {
    let (_dir, config, db, secrets) = profile_setup().await;
    let (token_addr, tokens) = token_server().await;
    let (provider_addr, provider_state) = provider_server(None, ANTHROPIC_SSE).await;
    let mut input = profile(
        &format!("http://{provider_addr}"),
        &format!("http://{token_addr}/token-form"),
        "anthropic",
    );
    input.access_token = Some("claude-token".into());
    input.expires_at = Some(future());
    input.extra_headers = vec![("anthropic-beta".into(), "oauth-2025-04-20".into())];
    provider_oauth::upsert_profile(&db, &config, &secrets, input)
        .await
        .unwrap();
    let config = Arc::new(config);
    let router = ProviderRouter::new(&config);
    provider_oauth::register_providers(&router, &db, &config, &secrets).await;

    let events = stream_events(router.get("acme_oauth"), "claude-test").await;
    assert_eq!(text_of(&events), "hello");
    let requests = provider_state.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].get("authorization").map(String::as_str),
        Some("Bearer claude-token")
    );
    assert!(!requests[0].contains_key("x-api-key"));
    let betas = requests[0]
        .get("anthropic-beta")
        .map(String::as_str)
        .unwrap_or_default();
    let betas: Vec<&str> = betas.split(',').collect();
    assert!(betas.contains(&"oauth-2025-04-20"));
    // The default 1h cache tier adds the extended TTL beta to the same header.
    assert!(betas.contains(&"extended-cache-ttl-2025-04-11"));
    assert_eq!(
        requests[0].get(":path").map(String::as_str),
        Some("/messages")
    );
    assert_eq!(tokens.requests.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn oauth_profile_validation_blocks_unsafe_values() {
    let dir = TempDir::new().unwrap();
    let mut config = test_config(&dir);
    config.allow_private_urls = false;
    let db = db::connect(&config).await.unwrap();
    let secrets = SecretStore::new(db.clone(), config.secrets_key.as_deref(), None);

    let mut input = profile("file:///tmp", "https://127.0.0.1/token", "chat");
    input.access_token = Some("token".into());
    let error = provider_oauth::upsert_profile(&db, &config, &secrets, input)
        .await
        .unwrap_err();
    assert!(
        error.contains("base URL") && error.contains("http(s)"),
        "{error}"
    );

    let mut input = profile("http://127.0.0.1:9", "https://127.0.0.1/token", "chat");
    input.access_token = Some("token".into());
    let error = provider_oauth::upsert_profile(&db, &config, &secrets, input)
        .await
        .unwrap_err();
    assert!(error.contains("private, loopback"), "{error}");

    let mut input = profile("https://example.com", "https://example.com/token", "chat");
    input.provider = "bad name".into();
    let error = provider_oauth::upsert_profile(&db, &config, &secrets, input)
        .await
        .unwrap_err();
    assert!(error.contains("provider must be"), "{error}");

    assert!(provider_oauth::validate_headers(&[("Authorization".into(), "x".into())]).is_err());
    assert!(provider_oauth::validate_headers(&[("X-Test".into(), "a\nb".into())]).is_err());
    assert!(provider_oauth::validate_headers(&[("anthropic-beta".into(), "x".into())]).is_ok());
}

#[tokio::test]
async fn oauth_account_id_and_expiry_are_read_from_jwt() {
    let payload = json!({
        "exp": 1_700_000_000i64,
        "https://api.openai.com/auth.chatgpt_account_id": "acct_123",
    });
    let encoded = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
    let token = format!("header.{encoded}.signature");
    assert_eq!(
        provider_oauth::account_id_from_token(&token).as_deref(),
        Some("acct_123")
    );
    let expiry = provider_oauth::expiry_from_token(&token).unwrap();
    assert!(expiry.starts_with("2023-11-14"), "{expiry}");
}

#[tokio::test]
async fn oauth_provider_is_selectable_through_the_settings_api() {
    use axum::http::StatusCode;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let dir = TempDir::new().unwrap();
    let config = test_config(&dir);
    let db = db::connect(&config).await.unwrap();
    let secrets = SecretStore::new(db.clone(), config.secrets_key.as_deref(), None);
    let mut input = profile("http://127.0.0.1:9", "http://127.0.0.1:9/token", "chat");
    input.access_token = Some("token".into());
    input.expires_at = Some(future());
    provider_oauth::upsert_profile(&db, &config, &secrets, input)
        .await
        .unwrap();
    drop(db);

    let state = personal_agent_backend::state::build_state(config)
        .await
        .unwrap();
    assert!(state.runtime.providers.is_available("acme_oauth"));

    let code = personal_agent_backend::services::pairing::create_pairing_code(&state.db, 10)
        .await
        .unwrap();
    let app = personal_agent_backend::routes::app(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/v1/pair")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"code": code, "device_name": "test", "platform": "macos"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    let token = value["token"].as_str().unwrap();

    let app = personal_agent_backend::routes::app(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .method("PUT")
                .uri("/v1/settings")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"values": {"model_provider": "acme_oauth"}}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let settings: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(settings["model_provider"], "acme_oauth");
    assert_eq!(settings["model"], "test-model");

    let app = personal_agent_backend::routes::app(state);
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .method("PUT")
                .uri("/v1/settings")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"values": {"model_provider": "not_registered"}}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}
