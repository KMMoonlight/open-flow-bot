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
    let response = raw_call(
        state,
        method,
        uri,
        Some(token),
        body.map(|value| (value.to_string(), "application/json".into())),
    )
    .await;
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn raw_call(
    state: &AppState,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<(String, String)>,
) -> axum::response::Response {
    let app = routes::app(state.clone());
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    if let Some((_, content_type)) = &body {
        builder = builder.header("content-type", content_type);
    }
    app.oneshot(
        builder
            .body(Body::from(body.map(|(value, _)| value).unwrap_or_default()))
            .unwrap(),
    )
    .await
    .unwrap()
}

async fn upload(
    state: &AppState,
    token: &str,
    name: &str,
    mime: &str,
    content: &str,
) -> (StatusCode, Value) {
    let boundary = "test-boundary";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: {mime}\r\n\r\n{content}\r\n--{boundary}--\r\n"
    );
    let response = raw_call(
        state,
        "POST",
        "/v1/files",
        Some(token),
        Some((body, format!("multipart/form-data; boundary={boundary}"))),
    )
    .await;
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[test]
fn openapi_documents_new_endpoints() {
    let spec: Value =
        serde_json::from_str(include_str!("../openapi.json")).expect("valid OpenAPI JSON");
    let paths = spec["paths"].as_object().unwrap();
    for path in [
        "/v1/bots/{bot_id}/settings",
        "/v1/bots/{bot_id}/restore",
        "/v1/conversations/{conversation_id}/export",
        "/v1/conversations/{conversation_id}/heartbeat",
        "/v1/conversations/{conversation_id}/heartbeat/pause",
        "/v1/conversations/{conversation_id}/heartbeat/resume",
        "/v1/files/{file_id}/text",
        "/v1/search/index",
        "/v1/webhooks/{webhook_id}/rotate-secret",
        "/v1/webhooks/{webhook_id}/deliveries",
        "/v1/subagents/{run_id}/cancel",
        "/v1/notifications/{notification_id}/unread",
        "/v1/approvals/{approval_id}",
        "/v1/devices",
        "/v1/lifecycle-hooks",
        "/v1/lifecycle-hooks/{hook_id}",
        "/v1/lifecycle-hooks/{hook_id}/deliveries",
        "/v1/lifecycle-hooks/{hook_id}/test",
    ] {
        assert!(paths.contains_key(path), "OpenAPI is missing {path}");
    }
}

/// 纯动作型写接口：路径/查询参数就够，没有 JSON 请求体；新增写接口时必须显式选择要不要文档化 body。
const BODY_LESS_ACTIONS: [&str; 19] = [
    "/v1/conversations/{conversation_id}/heartbeat/pause",
    "/v1/conversations/{conversation_id}/heartbeat/resume",
    "/v1/conversations/{conversation_id}/messages/{seq}/regenerate",
    "/v1/turns/{turn_id}/cancel",
    "/v1/snapshots/{snapshot_id}/restore",
    "/v1/notifications/read-all",
    "/v1/notifications/{notification_id}/read",
    "/v1/notifications/{notification_id}/unread",
    "/v1/jobs/{job_id}/run",
    "/v1/jobs/{job_id}/cancel",
    "/v1/skills/{name}/archive",
    "/v1/bots/{bot_id}/restore",
    "/v1/mcp/servers/{server_id}/refresh",
    "/v1/secrets/rotate",
    "/v1/devices/{device_id}/rotate",
    "/v1/webhooks/{webhook_id}/rotate-secret",
    "/v1/subagents/{run_id}/cancel",
    "/v1/search/index",
    "/v1/backups",
];

#[test]
fn openapi_is_consistent_for_the_docs_page() {
    let spec: Value =
        serde_json::from_str(include_str!("../openapi.json")).expect("valid OpenAPI JSON");

    // 每个分组都要在顶层 tags 里声明中文名与说明，否则控制台的「API 文档」页只能显示英文 slug。
    let tags = spec["tags"].as_array().expect("top-level tags");
    let declared: Vec<&str> = tags
        .iter()
        .map(|tag| tag["name"].as_str().expect("tag name"))
        .collect();
    for tag in tags {
        let name = tag["name"].as_str().unwrap();
        assert!(
            tag["x-displayName"].as_str().is_some_and(|v| !v.is_empty()),
            "tag {name} has no x-displayName"
        );
        assert!(
            tag["description"].as_str().is_some_and(|v| !v.is_empty()),
            "tag {name} has no description"
        );
    }

    let schemas = spec["components"]["schemas"].as_object().expect("schemas");
    let mut operations = 0;
    for (path, item) in spec["paths"].as_object().expect("paths") {
        for (method, op) in item.as_object().expect("path item") {
            assert!(
                op["summary"].as_str().is_some_and(|v| !v.is_empty()),
                "{method} {path} has no summary"
            );
            let op_tags = op["tags"].as_array().expect("tags");
            assert_eq!(op_tags.len(), 1, "{method} {path} needs exactly one tag");
            assert!(
                declared.contains(&op_tags[0].as_str().unwrap()),
                "{method} {path} uses undeclared tag {}",
                op_tags[0]
            );
            // public 接口必须显式写 security: []，否则工具会把顶层的 bearerAuth 继承下来。
            let security = op["security"].as_array().expect("explicit security");
            let responses = op["responses"].as_object().expect("responses");
            if security.is_empty() {
                // 例外：登录接口 401 表示"账号或密码错"，不是"缺 token"。
                // 这是唯一一个既公开又该回 401 的路径——放行必须写明理由，否则这个守卫
                // 会慢慢被"反正加个例外"侵蚀掉。
                let credential_rejection = path == "/v1/auth/login";
                assert!(
                    credential_rejection || !responses.contains_key("401"),
                    "{method} {path} is public but documents a 401"
                );
            } else {
                assert!(
                    responses.contains_key("401"),
                    "{method} {path} is authenticated but has no 401 response"
                );
            }
            // 参数表第三列直接显示说明，缺描述时页面上就只剩一个「—」。
            for param in op
                .get("parameters")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let name = param["name"].as_str().expect("parameter name");
                assert!(
                    param["description"].as_str().is_some_and(|v| !v.is_empty()),
                    "{method} {path} parameter {name} has no description"
                );
            }
            // 写接口的请求体要能渲染成示例：必须是 object schema，required 都真实存在。
            match op.get("requestBody") {
                Some(body) => {
                    let content = body["content"].as_object().expect("requestBody content");
                    let schema = content
                        .get("application/json")
                        .or_else(|| content.values().next())
                        .and_then(|entry| entry["schema"].as_object())
                        .expect("requestBody schema");
                    // 允许直接 $ref 到 components.schemas，文档页会跟着展开。
                    let schema = match schema.get("$ref").and_then(Value::as_str) {
                        Some(reference) => schemas
                            .get(reference.rsplit('/').next().unwrap())
                            .and_then(Value::as_object)
                            .unwrap_or_else(|| panic!("{method} {path} bad $ref {reference}")),
                        None => schema,
                    };
                    assert_eq!(
                        schema.get("type").and_then(Value::as_str),
                        Some("object"),
                        "{method} {path} requestBody should be an object schema"
                    );
                    // allOf / oneOf 拼出来的 schema 允许没有顶层 properties，文档页会合并后展开。
                    let properties = schema.get("properties").and_then(Value::as_object);
                    if properties.is_none() {
                        // 自由结构（settings 之类）只需要声明 additionalProperties。
                        assert!(
                            schema.contains_key("allOf")
                                || schema.contains_key("oneOf")
                                || schema.contains_key("additionalProperties"),
                            "{method} {path} requestBody has no fields"
                        );
                    }
                    if let Some(properties) = properties {
                        assert!(
                            !properties.is_empty(),
                            "{method} {path} requestBody has no fields"
                        );
                        for field in schema
                            .get("required")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                        {
                            let field = field.as_str().unwrap();
                            assert!(
                                properties.contains_key(field),
                                "{method} {path} requires unknown field {field}"
                            );
                        }
                    }
                }
                None => assert!(
                    !matches!(method.as_str(), "post" | "put" | "patch")
                        || BODY_LESS_ACTIONS.contains(&path.as_str()),
                    "{method} {path} changes state but documents no requestBody"
                ),
            }
            operations += 1;
        }
    }
    assert!(
        operations > 100,
        "expected a populated spec, got {operations}"
    );

    // 文档页会顺着 $ref 生成示例值，引用必须都能解析。
    fn walk(value: &Value, schemas: &serde_json::Map<String, Value>, owner: &str) {
        match value {
            Value::Object(map) => {
                if let Some(reference) = map.get("$ref").and_then(Value::as_str) {
                    let name = reference.rsplit('/').next().unwrap();
                    assert!(
                        schemas.contains_key(name),
                        "{owner} references unknown schema {reference}"
                    );
                }
                for child in map.values() {
                    walk(child, schemas, owner);
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, schemas, owner);
                }
            }
            _ => {}
        }
    }
    walk(&spec["paths"], schemas, "paths");
    walk(&spec["components"], schemas, "components");
}

#[tokio::test]
async fn bot_settings_and_tool_allowlist_roundtrip() {
    let (_dir, state, token) = setup().await;
    let (status, bot) = call(
        &state,
        &token,
        "POST",
        "/v1/bots",
        Some(json!({"name": "Ops", "description": "ops bot"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let bot_id = bot["id"].as_str().unwrap();

    let (status, updated) = call(
        &state,
        &token,
        "PUT",
        &format!("/v1/bots/{bot_id}/settings"),
        Some(json!({
            "allowed_tools": ["read_file", "mcp__mail__*"],
            "disabled_tools": ["shell"],
            "max_steps": 5,
            "approval_mode": "strict"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["settings"]["max_steps"], 5);

    let (status, fetched) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/bots/{bot_id}/settings"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["settings"]["allowed_tools"][0], "read_file");

    let (status, _) = call(
        &state,
        &token,
        "PUT",
        &format!("/v1/bots/{bot_id}/settings"),
        Some(json!({"unknown": true})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, fetched) = call(&state, &token, "GET", &format!("/v1/bots/{bot_id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["settings"]["disabled_tools"][0], "shell");
}

#[tokio::test]
async fn bot_list_can_include_archived_bots() {
    let (_dir, state, token) = setup().await;
    let (status, bot) = call(
        &state,
        &token,
        "POST",
        "/v1/bots",
        Some(json!({"name": "Temporary"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let bot_id = bot["id"].as_str().unwrap();

    let (status, _) = call(
        &state,
        &token,
        "DELETE",
        &format!("/v1/bots/{bot_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, active) = call(&state, &token, "GET", "/v1/bots", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !active
            .as_array()
            .unwrap()
            .iter()
            .any(|bot| bot["id"] == bot_id)
    );

    let (status, all) = call(
        &state,
        &token,
        "GET",
        "/v1/bots?include_archived=true",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let archived = all
        .as_array()
        .unwrap()
        .iter()
        .find(|bot| bot["id"] == bot_id)
        .expect("archived bot is listed");
    assert!(archived["archived_at"].is_string());

    let (status, restored) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/bots/{bot_id}/restore"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert!(restored["archived_at"].is_null());
}

#[tokio::test]
async fn uploaded_documents_are_extracted_and_readable() {
    let (_dir, state, token) = setup().await;
    let (status, file) = upload(
        &state,
        &token,
        "notes.md",
        "text/markdown",
        "Hello document\n\nSecond paragraph",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{file}");
    assert_eq!(file["text_available"], true);
    let file_id = file["id"].as_str().unwrap();

    let (status, text) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/files/{file_id}/text"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(text["text"].as_str().unwrap().contains("Hello document"));
    assert!(text["text"].as_str().unwrap().contains("Second paragraph"));

    let (status, _) = call(
        &state,
        &token,
        "DELETE",
        &format!("/v1/files/{file_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/files/{file_id}/text"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn conversation_pagination_export_and_search_filters() {
    let (_dir, state, token) = setup().await;
    let (status, conversation) = call(
        &state,
        &token,
        "POST",
        "/v1/conversations",
        Some(json!({"title": "Feature test"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let conversation_id = conversation["id"].as_str().unwrap();

    for (index, text) in ["/echo first-answer", "/echo second-answer"]
        .iter()
        .enumerate()
    {
        let (status, turn) = call(
            &state,
            &token,
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(json!({"text": text, "client_msg_id": format!("msg-{index}")})),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED, "{turn}");
        assert_eq!(turn["status"], "completed", "{turn}");
    }

    let (status, page) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/conversations/{conversation_id}/messages?limit=1&before_seq=999999"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["messages"].as_array().unwrap().len(), 1);
    assert_eq!(page["has_more"], true);
    let before_seq = page["first_seq"].as_i64().unwrap();
    let (status, older) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/conversations/{conversation_id}/messages?limit=10&before_seq={before_seq}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!older["messages"].as_array().unwrap().is_empty());

    let response = raw_call(
        &state,
        "GET",
        &format!("/v1/conversations/{conversation_id}/export?format=markdown"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(content_type.contains("text/markdown"));
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let markdown = String::from_utf8_lossy(&bytes);
    assert!(markdown.contains("first-answer"));

    let (status, hits) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/search?q=first-answer&role=assistant&conversation_id={conversation_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hits["mode"], "keyword");
    assert_eq!(hits["hits"].as_array().unwrap().len(), 1);
    assert_eq!(hits["hits"][0]["role"], "assistant");

    let (status, hits) = call(
        &state,
        &token,
        "GET",
        "/v1/search?q=nothingmatchesthis&role=tool",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(hits["hits"].as_array().unwrap().is_empty());

    let (status, _) = call(
        &state,
        &token,
        "GET",
        "/v1/search?q=first&role=invalid",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn webhook_deliveries_and_secret_rotation() {
    let (_dir, state, token) = setup().await;
    let (status, hook) = call(
        &state,
        &token,
        "POST",
        "/v1/webhooks",
        Some(json!({"name": "deliveries", "prompt_template": "/echo hook-ok"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let webhook_id = hook["id"].as_str().unwrap();
    let secret = hook["secret"].as_str().unwrap().to_string();

    let response = raw_call(
        &state,
        "POST",
        &format!("/v1/hooks/{secret}"),
        None,
        Some(("{\"text\":\"hello\"}".into(), "application/json".into())),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let (status, deliveries) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/webhooks/{webhook_id}/deliveries"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deliveries["deliveries"][0]["status"], "accepted");

    let (status, rotated) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/webhooks/{webhook_id}/rotate-secret"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let new_secret = rotated["secret"].as_str().unwrap();
    assert_ne!(new_secret, secret);

    let response = raw_call(
        &state,
        "POST",
        &format!("/v1/hooks/{secret}"),
        None,
        Some(("{\"text\":\"old\"}".into(), "application/json".into())),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = raw_call(
        &state,
        "POST",
        &format!("/v1/hooks/{new_secret}"),
        None,
        Some(("{\"text\":\"new\"}".into(), "application/json".into())),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn notification_read_state_and_delete() {
    let (_dir, state, token) = setup().await;
    let (_, me) = call(&state, &token, "GET", "/v1/me", None).await;
    let user_id = me["user"]["id"].as_str().unwrap();
    sqlx::query(
        "INSERT INTO notifications(id, user_id, bot_id, type, title, body, data_json, read_at, created_at) VALUES('n1', ?, NULL, 'test', 'Title', 'Body', '{}', NULL, ?)",
    )
    .bind(user_id)
    .bind(personal_agent_backend::db::now_iso())
    .execute(&state.db)
    .await
    .unwrap();

    let (status, unread) = call(
        &state,
        &token,
        "GET",
        "/v1/notifications?limit=10&offset=0",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unread["unread_count"], 1);
    assert_eq!(unread["entries"].as_array().unwrap().len(), 1);

    let (status, _) = call(&state, &token, "POST", "/v1/notifications/n1/unread", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, count) = call(
        &state,
        &token,
        "GET",
        "/v1/notifications/unread-count",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(count["unread_count"], 1);

    let (status, _) = call(&state, &token, "DELETE", "/v1/notifications/n1", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn browser_credentials_are_encrypted_and_listed_without_passwords() {
    use base64::Engine as _;

    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.secrets_key = Some(base64::engine::general_purpose::STANDARD.encode([3u8; 32]));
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
    let paired: Value = serde_json::from_slice(&bytes).unwrap();
    let token = paired["token"].as_str().unwrap();

    let (status, saved) = call(
        &state,
        token,
        "PUT",
        "/v1/browser/credentials",
        Some(json!({
            "site": "https://Example.com/login",
            "username": "alice",
            "password": "hunter2",
            "password_selector": "#password"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["site"], "example.com");
    assert_eq!(saved["username"], "alice");
    assert!(saved.get("password").is_none());

    let (status, listed) = call(&state, token, "GET", "/v1/browser/credentials", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed["credentials"].as_array().unwrap().len(), 1);
    assert_eq!(listed["credentials"][0]["site"], "example.com");
    assert_eq!(listed["credentials"][0]["username"], "alice");
    assert!(listed["credentials"][0].get("password").is_none());

    let raw: (String,) = sqlx::query_as(
        "SELECT value_ciphertext FROM secrets WHERE name LIKE 'browser_credential.%'",
    )
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert!(!raw.0.contains("hunter2"));

    let (status, deleted) = call(
        &state,
        token,
        "DELETE",
        "/v1/browser/credentials?site=example.com",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deleted}");
    assert_eq!(deleted["deleted"], true);
}

/// OpenAPI 覆盖性守卫：`src/routes/mod.rs` 里注册的每条路径都要在 `openapi.json` 里出现。
///
/// 原来的 `openapi_documents_new_endpoints` 只检查一张**手写的 18 条清单**——新增路由时
/// 忘了写文档，那条测试照样绿。这里改成从源码里抽路径，**新加路由不写文档就会红**。
///
/// 已知限制（也是本文件存在的原因）：`openapi.json` 的 200 响应**没有 schema**，
/// 目前只有路径、摘要与认证要求。响应形状的权威契约是生成的
/// `admin/src/api-types/*.ts`（见 `tests/api_types.rs`），两边一起才是完整描述。
#[test]
fn openapi_documents_every_route() {
    let spec: Value =
        serde_json::from_str(include_str!("../openapi.json")).expect("valid OpenAPI JSON");
    let paths = spec["paths"].as_object().expect("paths object");

    let source = include_str!("../src/routes/mod.rs");
    let mut missing = Vec::new();
    let mut checked = 0;
    for chunk in source.split(".route(\"").skip(1) {
        let Some(path) = chunk.split('"').next() else {
            continue;
        };
        // 两个 openapi 端点是文档自身的发布口，不需要自我描述。
        if path.ends_with("openapi.json") {
            continue;
        }
        checked += 1;
        if !paths.contains_key(path) {
            missing.push(path.to_string());
        }
    }

    assert!(checked > 50, "只解析出 {checked} 条路由，抽取逻辑可能失效");
    assert!(
        missing.is_empty(),
        "openapi.json 缺少这些已注册的路由:\n  {}",
        missing.join("\n  ")
    );
}
