//! 首次启动与管理员路径。
//!
//! 这五个端点此前**没有任何测试**（`/v1/ready`、`/v1/setup/status`、
//! `/v1/auth/password/setup`、`/v1/pair/codes`、`/v1/config/restart`）。它们恰好是
//! "装完就用"和"只有管理员能调"的两类路径——坏了最难被发现，权限写错最难被察觉。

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

async fn test_state() -> (TempDir, AppState) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    // 指向没人监听的端口：readiness 里的 executor 探测必然失败。
    config.executor_url = "http://127.0.0.1:9".into();
    let state = build_state(config).await.unwrap();
    (dir, state)
}

fn request(method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    builder
        .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
        .unwrap()
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

async fn call(
    state: &AppState,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let app = routes::app(state.clone());
    let response = app
        .oneshot(request(method, uri, token, body))
        .await
        .unwrap();
    let status = response.status();
    (status, body_json(response).await)
}

async fn pair(state: &AppState) -> String {
    let code = create_pairing_code(&state.db, 10).await.unwrap();
    let (status, value) = call(
        state,
        "POST",
        "/v1/pair",
        None,
        Some(json!({"code": code, "device_name": "t", "platform": "macos"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    value["token"].as_str().unwrap().to_string()
}

/// readiness 必须**在依赖不可用时返回 503**——编排器和部署脚本全靠它，
/// 一个永远 200 的 readiness 比没有更糟。
#[tokio::test]
async fn ready_reports_503_when_the_executor_is_unreachable() {
    let (_dir, state) = test_state().await;
    let (status, value) = call(&state, "GET", "/v1/ready", None, None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{value}");
    assert_eq!(value["status"], "not_ready", "{value}");
    // 数据库是好的，executor 是坏的——响应要能区分，否则排障只能猜。
    assert_eq!(value["database"], true, "{value}");
    assert_eq!(value["executor"], false, "{value}");
}

/// 首次启动向导靠 `/v1/setup/status` 决定把用户送去哪一步。
///
/// 注意语义：迁移会种一个 `default` 用户（并被 0042 提升为 admin），所以**空库的
/// `needs_setup` 是 false**，新建部署真正缺的是密码与配对。
#[tokio::test]
async fn setup_status_tracks_the_onboarding_steps() {
    let (_dir, state) = test_state().await;

    let (status, value) = call(&state, "GET", "/v1/setup/status", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["users"], 1, "迁移会种一个 default 用户: {value}");
    assert_eq!(value["needs_setup"], false, "{value}");
    assert_eq!(value["needs_password"], true, "还没设密码: {value}");
    assert_eq!(value["needs_pairing"], true, "还没有设备: {value}");

    // 设好密码、配对一台设备之后，标记应落下。
    let hash = personal_agent_backend::services::password::hash_password("correct horse battery");
    personal_agent_backend::db::users::set_password(
        &state.db,
        "default",
        &hash,
        &personal_agent_backend::db::now_iso(),
    )
    .await
    .unwrap();
    let _ = pair(&state).await;

    let (status, value) = call(&state, "GET", "/v1/setup/status", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["needs_password"], false, "{value}");
    assert_eq!(value["needs_pairing"], false, "{value}");
}

/// 首次设置密码只能是**一次性的**：设过之后再调必须 409，否则任何人都能改管理员密码。
#[tokio::test]
async fn initial_password_setup_is_one_shot() {
    let (_dir, state) = test_state().await;
    personal_agent_backend::db::users::create_user(&state.db, "owner", None)
        .await
        .unwrap();

    let (status, value) = call(
        &state,
        "POST",
        "/v1/auth/password/setup",
        None,
        Some(json!({"password": "correct horse battery"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{value}");

    let (status, _) = call(
        &state,
        "POST",
        "/v1/auth/password/setup",
        None,
        Some(json!({"password": "another long password"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "已有密码时再次设置必须被拒绝");
}

/// 弱密码不能因为"是首次设置"就被放过。
#[tokio::test]
async fn initial_password_setup_rejects_weak_passwords() {
    let (_dir, state) = test_state().await;
    personal_agent_backend::db::users::create_user(&state.db, "owner", None)
        .await
        .unwrap();
    let (status, _) = call(
        &state,
        "POST",
        "/v1/auth/password/setup",
        None,
        Some(json!({"password": "short"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// 签发配对码需要有效设备 token；这条以前没人守。
#[tokio::test]
async fn pairing_codes_require_a_device_token() {
    let (_dir, state) = test_state().await;

    let (status, _) = call(&state, "POST", "/v1/pair/codes", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let token = pair(&state).await;
    let (status, value) = call(&state, "POST", "/v1/pair/codes", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert!(
        value["code"].as_str().is_some_and(|code| !code.is_empty()),
        "{value}"
    );
    assert!(value["expires_in"].as_i64().unwrap_or(0) > 0, "{value}");
}

/// 重启接口要 `confirm: true`，且**普通用户不能调**（`Admin` 提取器守）。
///
/// 容器内的真实重启路径不在这里测：那会真的去重启跑测试的进程。
#[tokio::test]
async fn config_restart_is_admin_only_and_requires_confirm() {
    let (_dir, state) = test_state().await;

    // 普通用户：先建一个 role=user 的账号，再给它配一台设备。
    let member = personal_agent_backend::db::users::create_user(&state.db, "member", None)
        .await
        .unwrap();
    let code = personal_agent_backend::services::pairing::create_pairing_code_for_user(
        &state.db, &member.id, 10,
    )
    .await
    .unwrap();
    let (status, value) = call(
        &state,
        "POST",
        "/v1/pair",
        None,
        Some(json!({"code": code, "device_name": "m", "platform": "macos"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let member_token = value["token"].as_str().unwrap().to_string();

    let (status, value) = call(
        &state,
        "POST",
        "/v1/config/restart",
        Some(&member_token),
        Some(json!({"confirm": true})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "普通用户必须被挡住: {value}");

    // 管理员（迁移种下的 default 用户）缺 confirm 时是 400。
    let admin_token = pair(&state).await;
    let (status, _) = call(
        &state,
        "POST",
        "/v1/config/restart",
        Some(&admin_token),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
