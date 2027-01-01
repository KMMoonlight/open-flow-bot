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
    setup_with_queue(false).await
}

async fn setup_with_queue(enabled: bool) -> (TempDir, AppState, String, String) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.conversation_queue_enabled = enabled;
    config.conversation_queue_user_ids.clear();
    config.conversation_queue_dispatch = false;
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
    let app = routes::workspace(state.clone());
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
    let app = routes::workspace(state.clone());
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
async fn conversation_receipts_keep_older_failures_reachable() {
    let (_dir, state, alice, bob) = setup().await;
    let (_, chat) = call(&state, &alice, "POST", "/v1/conversations", Some(json!({}))).await;
    let path = format!("/v1/conversations/{}", chat["id"].as_str().unwrap());
    let (_, turn) = call(
        &state,
        &alice,
        "POST",
        &format!("{path}/turns"),
        Some(json!({"text": "/echo hello", "client_msg_id": "start"})),
    )
    .await;
    sqlx::query(
        "WITH RECURSIVE n(v) AS (VALUES(1) UNION ALL SELECT v+1 FROM n WHERE v<41)
         INSERT INTO turn_instructions(id,turn_id,client_msg_id,request_hash,status,created_at,applied_at)
         SELECT v,?,v,v,'applied','t','t' FROM n",
    )
    .bind(turn["id"].as_str().unwrap())
    .execute(&state.db)
    .await
    .unwrap();
    let url = format!("{path}/instructions");
    let (_, ok) = call(&state, &alice, "GET", &url, None).await;
    assert_eq!(ok["has_older_issues"], false);
    sqlx::query("UPDATE turn_instructions SET status='unconfirmed',text='check',applied_at=NULL WHERE id='1'")
        .execute(&state.db).await.unwrap();
    let (_, recent) = call(&state, &alice, "GET", &url, None).await;
    assert_eq!(recent["has_older_issues"], true);
    let earlier = format!("{url}?before_seq={}", recent["next_before_seq"]);
    let (_, page) = call(&state, &alice, "GET", &earlier, None).await;
    assert_eq!(page["items"][0]["text"], "check");
    assert_eq!(page["has_older_issues"], false);
    assert_eq!(
        call(&state, &bob, "GET", &url, None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn conversation_pinning_is_private_idempotent_and_precedes_pagination() {
    let (_dir, state, alice, bob) = setup().await;
    let path = "/v1/conversations";
    let (_, old) = call(&state, &alice, "POST", path, Some(json!({"title": "你好"}))).await;
    let id = old["id"].as_str().unwrap();
    let chat = format!("{path}/{id}");
    let patch = |pinned| Some(json!({"pinned": pinned}));
    let (status, _) = call(&state, &bob, "PATCH", &chat, patch(true)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, original) = call(&state, &alice, "GET", &chat, None).await;
    assert_eq!(original["pinned_at"], Value::Null);
    let (renamed, pinned) = tokio::join!(
        call(
            &state,
            &alice,
            "PATCH",
            &chat,
            Some(json!({"title": "  今日行情  "}))
        ),
        call(&state, &alice, "PATCH", &chat, patch(true))
    );
    assert_eq!(renamed.0, StatusCode::OK);
    assert_eq!(pinned.0, StatusCode::OK);
    let (_, saved) = call(&state, &alice, "GET", &chat, None).await;
    assert_eq!(saved["title"], "今日行情");
    assert!(saved["pinned_at"].is_string());
    let (_, sync) = call(&state, &alice, "GET", "/v1/sync", None).await;
    assert_eq!(sync["conversations"][0]["pinned_at"], saved["pinned_at"]);
    let (_, newer) = call(&state, &alice, "POST", path, Some(json!({}))).await;
    sqlx::query("UPDATE conversations SET updated_at='2099-01-01T00:00:00.000Z' WHERE id=?")
        .bind(newer["id"].as_str().unwrap())
        .execute(&state.db)
        .await
        .unwrap();
    let (_, recent) = call(&state, &alice, "GET", path, None).await;
    assert_eq!(recent[0]["id"], newer["id"]);
    let (_, again) = call(&state, &alice, "PATCH", &chat, patch(true)).await;
    assert_eq!(again["pinned_at"], saved["pinned_at"]);
    assert_eq!(again["updated_at"], saved["updated_at"]);
    let first = "/v1/conversations?pinned_first=true&limit=1";
    let (_, rows) = call(&state, &alice, "GET", first, None).await;
    assert_eq!(rows[0]["id"], id);
    assert_eq!(rows[0]["pinned_at"], saved["pinned_at"]);
    let (_, next) = call(&state, &alice, "GET", &format!("{first}&offset=1"), None).await;
    assert_eq!(next[0]["id"], newer["id"]);
    let (_, unpinned) = call(&state, &alice, "PATCH", &chat, patch(false)).await;
    assert!(unpinned["pinned_at"].is_null());
    assert_eq!(unpinned["updated_at"], saved["updated_at"]);
    let (_, rows) = call(&state, &alice, "GET", first, None).await;
    assert_eq!(rows[0]["id"], newer["id"]);
}

#[tokio::test]
async fn files_are_scoped_to_their_owner() {
    let (_dir, state, alice, bob) = setup().await;
    let boundary = "BOUNDARY";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"alice.txt\"\r\nContent-Type: text/plain\r\n\r\nalice-only\r\n--{boundary}--\r\n"
    );
    let app = routes::workspace(state.clone());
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
    for query in ["q=ALICE", &format!("id={file_id}")] {
        let path = format!("/v1/files?{query}");
        let (status, rows) = call(&state, &alice, "GET", &path, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(rows[0]["name"], "alice.txt");
        let (_, others) = call(&state, &bob, "GET", &path, None).await;
        assert_eq!(others, json!([]));
    }
    for query in ["q=%25", "q=_", "q=ALICE&offset=1", "q=other", "id=missing"] {
        let path = format!("/v1/files?{query}");
        let (_, rows) = call(&state, &alice, "GET", &path, None).await;
        assert_eq!(rows, json!([]));
    }
}

#[tokio::test]
async fn avatar_choices_are_scoped_and_can_be_reset() {
    let (_dir, state, alice, bob) = setup().await;
    let (_, before) = call(&state, &alice, "GET", "/v1/me", None).await;
    assert_eq!(before["user"]["avatar"], "");
    for (value, status, expected) in [
        ("face:3", StatusCode::OK, "face:3"),
        ("face:6", StatusCode::OK, "face:6"),
        ("face:24", StatusCode::OK, "face:24"),
        ("face:25", StatusCode::BAD_REQUEST, "face:24"),
        ("face:0", StatusCode::BAD_REQUEST, "face:24"),
        ("face:01", StatusCode::BAD_REQUEST, "face:24"),
        ("face:+1", StatusCode::BAD_REQUEST, "face:24"),
        ("", StatusCode::OK, ""),
    ] {
        let (actual, _) = call(
            &state,
            &alice,
            "PUT",
            "/v1/settings",
            Some(json!({"values":{"user_avatar":value}})),
        )
        .await;
        assert_eq!(actual, status);
        let (_, me) = call(&state, &alice, "GET", "/v1/me", None).await;
        let (_, settings) = call(&state, &alice, "GET", "/v1/settings", None).await;
        let (_, other) = call(&state, &bob, "GET", "/v1/me", None).await;
        assert_eq!(me["user"]["avatar"], expected);
        assert_eq!(settings["user_avatar"], expected);
        assert_eq!(other["user"]["avatar"], "");
    }
    let (_, bot) = call(
        &state,
        &alice,
        "POST",
        "/v1/bots",
        Some(json!({"name":"助手","avatar":"clay:cloud"})),
    )
    .await;
    let url = format!("/v1/bots/{}", bot["id"].as_str().unwrap());
    let (status, team) = call(
        &state,
        &alice,
        "POST",
        "/v1/teams",
        Some(json!({
            "name":"头像测试",
            "coordinator_id":bot["id"],
            "members":[{"bot_id":bot["id"]}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let team_url = format!("/v1/teams/{}", team["id"].as_str().unwrap());
    for (token, value, status, expected) in [
        (&alice, "clay:drop", StatusCode::OK, json!("clay:drop")),
        (&alice, "clay:cat:9", StatusCode::OK, json!("clay:cat:9")),
        (&bob, "", StatusCode::NOT_FOUND, json!("clay:cat:9")),
        (
            &alice,
            "clay:planet:0",
            StatusCode::OK,
            json!("clay:planet:0"),
        ),
        (&alice, "", StatusCode::OK, Value::Null),
    ] {
        let (actual, _) = call(&state, token, "PATCH", &url, Some(json!({"avatar":value}))).await;
        assert_eq!(actual, status);
        let (_, saved) = call(&state, &alice, "GET", &url, None).await;
        assert_eq!(saved["avatar"], expected);
        let (_, group) = call(&state, &alice, "GET", &team_url, None).await;
        assert_eq!(group["members"][0]["avatar"], expected);
    }
    for value in [
        "clay:unknown:1",
        "clay:cat:10",
        "clay:fox:2:3",
        "photo:private",
    ] {
        let (status, _) = call(&state, &alice, "PATCH", &url, Some(json!({"avatar":value}))).await;
        assert_eq!(status, StatusCode::OK);
        let (status, group) = call(&state, &alice, "GET", &team_url, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(group["members"][0]["avatar"], Value::Null);
    }
}

#[tokio::test]
async fn avatar_images_are_validated_private_and_replaced() {
    use base64::prelude::{BASE64_STANDARD, Engine};

    fn picture(side: u32) -> String {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, side, side);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![127; (side * side * 4) as usize])
            .unwrap();
        writer.finish().unwrap();
        format!("data:image/png;base64,{}", BASE64_STANDARD.encode(data))
    }

    let (_dir, state, alice, bob) = setup().await;
    let save = |value: String| {
        call(
            &state,
            &alice,
            "PUT",
            "/v1/settings",
            Some(json!({"values":{"user_avatar":value}})),
        )
    };
    let (status, settings) = save(picture(128)).await;
    assert_eq!(status, StatusCode::OK);
    let id = settings["user_avatar"].as_str().unwrap();
    assert!(id.starts_with("photo:"));
    let path = format!("/v1/avatars/{id}");
    assert_eq!(
        call(&state, &alice, "GET", &path, None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        call(&state, &bob, "GET", &path, None).await.0,
        StatusCode::NOT_FOUND
    );
    for invalid in [
        picture(129),
        id.to_owned(),
        "https://example.invalid/avatar.png".into(),
        "data:image/png;base64,VEVYVA==".into(),
        format!("data:image/png;base64,{}", "A".repeat(102401)),
    ] {
        assert_eq!(save(invalid).await.0, StatusCode::BAD_REQUEST);
    }
    let (_, profile) = call(&state, &alice, "GET", "/v1/me", None).await;
    assert_eq!(profile["user"]["avatar"], id);
    let (status, settings) = save(picture(128)).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(settings["user_avatar"], id);
    assert_eq!(
        call(&state, &alice, "GET", &path, None).await.0,
        StatusCode::NOT_FOUND
    );
    let next = format!("/v1/avatars/{}", settings["user_avatar"].as_str().unwrap());
    assert_eq!(save("face:2".into()).await.0, StatusCode::OK);
    assert_eq!(
        call(&state, &alice, "GET", &next, None).await.0,
        StatusCode::NOT_FOUND
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM user_avatars")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn settings_are_per_user() {
    let (_dir, state, alice, bob) = setup().await;
    let (status, _) = call(
        &state,
        &alice,
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"max_steps": 7, "busy_send_mode":"direct"}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, alice_settings) = call(&state, &alice, "GET", "/v1/settings", None).await;
    let (_, bob_settings) = call(&state, &bob, "GET", "/v1/settings", None).await;
    assert_eq!(alice_settings["max_steps"], 7);
    assert_eq!(bob_settings["max_steps"], 200);
    assert_eq!(alice_settings["busy_send_mode"], "direct");
    assert_eq!(bob_settings["busy_send_mode"], "queue");
    let (status, _) = call(
        &state,
        &alice,
        "PUT",
        "/v1/settings",
        Some(json!({"values":{"busy_send_mode":"unexpected","max_steps":9}})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, me) = call(&state, &alice, "GET", "/v1/me", None).await;
    assert_eq!(me["busy_send_mode"], "direct");
    let (_, after) = call(&state, &alice, "GET", "/v1/settings", None).await;
    assert_eq!(after["max_steps"], 7);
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

#[tokio::test]
async fn web_users_can_login_reset_password_and_keep_their_own_bots_and_credentials() {
    let (_dir, state, admin, other) = setup().await;
    let (status, created) = call(
        &state,
        &admin,
        "POST",
        "/v1/users",
        Some(json!({
            "name": "Web Member", "password": "member-password-123"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["user"]["has_password"], true);
    assert!(created["user"].get("password_hash").is_none());
    let user_id = created["user"]["id"].as_str().unwrap();
    let (status, _) = call(
        &state,
        &admin,
        "POST",
        "/v1/users",
        Some(json!({
            "name": "web member", "password": "another-password"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(
        &state,
        &admin,
        "POST",
        "/v1/users",
        Some(json!({
            "name": "Bad Password", "password": "short"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, login) = call(
        &state,
        "",
        "POST",
        "/v1/auth/login",
        Some(json!({
            "username": "web member", "password": "member-password-123"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{login}");
    let token = login["token"].as_str().unwrap();
    let (status, profile) = call(&state, token, "GET", "/v1/me", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(profile["user"]["role"], "user");
    assert_eq!(profile["platform"], "web");
    let (status, _) = call(
        &state,
        token,
        "POST",
        "/v1/users",
        Some(json!({"name": "Forbidden"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    for name in ["Writing Bot", "Research Bot"] {
        let (status, bot) = call(
            &state,
            token,
            "POST",
            "/v1/bots",
            Some(json!({"name": name})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{bot}");
        let id = bot["id"].as_str().unwrap();
        let (status, _) = call(&state, &other, "GET", &format!("/v1/bots/{id}"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (_, bots) = call(&state, token, "GET", "/v1/bots", None).await;
    assert!(bots.as_array().unwrap().len() >= 2);
    for user_token in [token, &other] {
        let (status, saved) = call(
            &state,
            user_token,
            "PUT",
            "/v1/secrets/external_service",
            Some(json!({
                "value": format!("Bearer private-{user_token}")
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert!(saved.get("value").is_none());
    }
    assert_eq!(
        state
            .secrets
            .get(user_id, "external_service")
            .await
            .unwrap(),
        Some(format!("Bearer private-{token}"))
    );
    let (_, listed) = call(&state, token, "GET", "/v1/secrets", None).await;
    assert_eq!(listed["entries"].as_array().unwrap().len(), 1);
    assert!(!listed.to_string().contains("Bearer private-"));
    let (_, credential) = call(
        &state,
        token,
        "PUT",
        "/v1/browser/credentials",
        Some(json!({
            "site": "https://example.com", "username": "member", "password": "private-site-password"
        })),
    )
    .await;
    assert!(credential.get("password").is_none());
    let (_, foreign) = call(&state, &other, "GET", "/v1/browser/credentials", None).await;
    assert_eq!(foreign["credentials"], json!([]));

    let (status, _) = call(
        &state,
        token,
        "PATCH",
        &format!("/v1/users/{user_id}"),
        Some(json!({"password": "not-authorized"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &state,
        &admin,
        "PATCH",
        &format!("/v1/users/{user_id}"),
        Some(json!({"password": "new-password-123"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&state, token, "GET", "/v1/me", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &state,
        "",
        "POST",
        "/v1/auth/login",
        Some(json!({"username": "Web Member", "password": "member-password-123"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, logged_in) = call(
        &state,
        "",
        "POST",
        "/v1/auth/login",
        Some(json!({"username": "Web Member", "password": "new-password-123"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let new_token = logged_in["token"].as_str().unwrap();
    let (status, _) = call(
        &state,
        new_token,
        "POST",
        "/v1/auth/password",
        Some(json!({"current": "wrong", "new": "self-password-123"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &state,
        new_token,
        "POST",
        "/v1/auth/password",
        Some(json!({"current": "new-password-123", "new": "self-password-123"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let stored: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert!(!stored.contains("self-password-123"));
    let audit: Vec<(String,)> =
        sqlx::query_as("SELECT detail_json FROM audit_log WHERE target = ?")
            .bind(user_id)
            .fetch_all(&state.db)
            .await
            .unwrap();
    assert!(
        audit
            .iter()
            .all(|(detail,)| !detail.contains("password-123"))
    );
}

#[tokio::test]
async fn only_owner_can_continue_a_checkpointed_queued_turn() {
    use personal_agent_backend::db::turns;
    let (_dir, state, alice, bob) = setup().await;
    let (status, conv) = call(&state, &alice, "POST", "/v1/conversations", Some(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED);
    let cid = conv["id"].as_str().unwrap();
    let uid = conv["user_id"].as_str().unwrap();
    turns::insert_queued_from_conversation(&state.db, "queued-test", cid, uid, "msg-1")
        .await
        .unwrap();
    sqlx::query("INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at) VALUES('msg',?,'queued-test','user','/echo ready','now')")
        .bind(cid).execute(&state.db).await.unwrap();
    assert!(
        turns::save_checkpoint(&state.db, "queued-test", "{}")
            .await
            .unwrap()
    );
    turns::recover_interrupted(&state.db).await.unwrap();

    let path = "/v1/turns/queued-test/resume";
    let (status, _) = call(&state, &bob, "POST", path, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, resumed) = call(&state, &alice, "POST", path, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resumed["id"], "queued-test");
    assert_eq!(resumed["status"], "completed");
    assert_eq!(resumed["can_resume"], false);
}

#[tokio::test]
async fn queue_is_private_and_attachments_must_belong_to_the_sender() {
    let (_dir, state, alice, bob) = setup_with_queue(true).await;
    let (_, c) = call(&state, &alice, "POST", "/v1/conversations", Some(json!({}))).await;
    let path = format!("/v1/conversations/{}/queue", c["id"].as_str().unwrap());
    let (_, me) = call(&state, &bob, "GET", "/v1/me", None).await;
    sqlx::query("INSERT INTO files(id,user_id,sha256,name,mime,size,path,created_at) VALUES('private-file', ?, 'hash', 'private', 'text/plain', 10, 'path', '2026')")
        .bind(me["user"]["id"].as_str().unwrap()).execute(&state.db).await.unwrap();
    let bad = json!({"text":"test","client_msg_id":"one","attachments":["private-file"]});
    let (status, _) = call(&state, &alice, "POST", &path, Some(bad)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let body = json!({"text":"secret message","client_msg_id":"one"});
    let (status, first) = call(&state, &alice, "POST", &path, Some(body.clone())).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let item = first["receipt"]["id"].as_str().unwrap();
    for (method, suffix, body) in [
        ("GET", String::new(), None),
        ("POST", String::new(), Some(body)),
        (
            "PATCH",
            format!("/{item}"),
            Some(json!({"revision":1,"text":"edit","attachments":[]})),
        ),
        ("DELETE", format!("/{item}?revision=1"), None),
        ("DELETE", "?revision=1".into(), None),
        (
            "POST",
            "/reorder".into(),
            Some(json!({"revision":1,"ids":[item]})),
        ),
        ("POST", "/pause".into(), Some(json!({"revision":1}))),
        ("POST", "/resume".into(), Some(json!({"revision":1}))),
    ] {
        let (status, result) = call(&state, &bob, method, &format!("{path}{suffix}"), body).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(!result.to_string().contains("secret message"));
    }
    let (status, _) = call(
        &state,
        &alice,
        "PATCH",
        &format!("{path}/{item}"),
        Some(json!({"revision":1,"text":"edit","attachments":["private-file"]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let bob_id = me["user"]["id"].as_str().unwrap();
    assert!(
        personal_agent_backend::db::queue::for_export(&state.db, bob_id)
            .await
            .unwrap()
            .is_empty()
    );
    let (status, sync) = call(&state, &bob, "GET", "/v1/sync?since_seq=0", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!sync.to_string().contains(item));
    assert!(!sync.to_string().contains("secret message"));
    let (_, snapshot) = call(&state, &alice, "GET", &path, None).await;
    assert_eq!(snapshot["revision"], 1);
    assert_eq!(snapshot["items"], first["items"]);
}

#[tokio::test]
async fn execution_log_scopes_cursors_conversations_and_every_link_even_for_admin() {
    let (_dir, mut state, alice, bob) = setup().await;
    let config = std::sync::Arc::make_mut(&mut state.config);
    config.execution_records_enabled = true;
    config.execution_records_user_ids.clear();
    let mut convs = vec![];
    for (token, id) in [(&alice, "parent"), (&alice, "child"), (&bob, "foreign")] {
        let (_, c) = call(&state, token, "POST", "/v1/conversations", Some(json!({}))).await;
        let cid = c["id"].as_str().unwrap();
        sqlx::query("INSERT INTO turns(id,conversation_id,user_id,bot_id,status,created_at,started_at,finished_at,origin,total_tokens,cost_usd,error)
                     SELECT ?,id,user_id,bot_id,'completed','2026-12-29','2026-12-29','2026-12-29','interactive',200,0.12,'PRIVATE_ERROR' FROM conversations WHERE id=?")
            .bind(id).bind(cid).execute(&state.db).await.unwrap();
        sqlx::query(
            "INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at)
                     VALUES(?,?,?,'user','密码是PRIVATE_GOAL','2026-12-29')",
        )
        .bind(id)
        .bind(cid)
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
        convs.push(cid.to_owned());
    }
    for (child, cid) in [("child", &convs[1]), ("foreign", &convs[2])] {
        sqlx::query("INSERT INTO subagent_runs(id,parent_conversation_id,child_conversation_id,parent_turn_id,child_turn_id,user_id,goal,status,created_at)
            SELECT ?,?,?,'parent',?,user_id,'PRIVATE_SUBGOAL','completed','2026' FROM turns WHERE id='parent'")
            .bind(child).bind(&convs[0]).bind(cid).bind(child).execute(&state.db).await.unwrap();
        sqlx::query("INSERT INTO files(id,user_id,sha256,name,mime,size,path,created_at)
            SELECT id,user_id,'hash',id||'.txt','text/plain',9,'PRIVATE_PATH','2026' FROM turns WHERE id=?")
            .bind(child).execute(&state.db).await.unwrap();
        sqlx::query(
            "INSERT INTO message_attachments (message_seq,file_id) SELECT seq,? FROM messages WHERE turn_id='parent'",
        )
        .bind(child)
        .execute(&state.db)
        .await
        .unwrap();
    }
    sqlx::query("INSERT INTO approvals(id,turn_id,tool_call_id,tool_name,action_json,status,expires_at,created_at,answer)
        VALUES('a','parent','call','ask_user','PRIVATE_ARGS','allowed','2099','2026','PRIVATE_ANSWER')")
        .execute(&state.db).await.unwrap();
    for (kind, payload, owner) in [
        ("turn.started", "{}", "parent"),
        (
            "tool.started",
            r#"{"tool":"read_file","arguments":"PRIVATE_ARGS"}"#,
            "parent",
        ),
        (
            "tool.finished",
            r#"{"tool":"shell","status":"ok","duration_ms":8}"#,
            "foreign",
        ),
        (
            "tool.finished",
            r#"{"tool":"read_file","status":"ok","duration_ms":7,"output_preview":"PRIVATE_OUTPUT"}"#,
            "parent",
        ),
        ("tool.started", r#"{"tool":"PRIVATE_TOOL"}"#, "parent"),
        ("tool.finished", "invalid metadata", "parent"),
        ("turn.completed", "{}", "parent"),
        ("tool.started", r#"{"tool":"shell"}"#, "parent"),
    ] {
        sqlx::query(
            "INSERT INTO events(type,conversation_id,turn_id,payload_json,user_id,created_at)
            SELECT ?,?,'parent',?,user_id,'2026' FROM turns WHERE id=?",
        )
        .bind(kind)
        .bind(&convs[0])
        .bind(payload)
        .bind(owner)
        .execute(&state.db)
        .await
        .unwrap();
    }
    let detail = "/v1/turns/parent/execution";
    let (status, body) = call(&state, &alice, "GET", detail, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!body.to_string().contains("PRIVATE"));
    assert!(!body.to_string().contains("foreign"));
    assert_eq!(body["summary"]["status"], "completed");
    assert_eq!(body["summary"]["action"], "completed");
    assert!(body["summary"]["review_status"].is_null());
    assert_eq!(body["summary"]["incomplete"], true);
    assert_eq!(body["total_tokens"], 200);
    assert_eq!(body["cost_usd"], 0.12);
    assert_eq!(body["steps"].as_array().unwrap().len(), 6);
    assert_eq!(body["steps"][2]["duration_ms"], 7);
    assert_eq!(body["steps"][3]["tool"], "other");
    assert_eq!(body["approvals"][0]["status"], "allowed");
    assert_eq!(body["files"][0]["name"], "child.txt");
    assert_eq!(body["participants"][0]["turn_id"], "child");
    assert_eq!(
        call(&state, &bob, "GET", detail, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&state, &alice, "GET", "/v1/turns/foreign/execution", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&state, &alice, "GET", "/v1/executions?before=foreign", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (_, empty) = call(
        &state,
        &alice,
        "GET",
        &format!("/v1/executions?conversation_id={}", convs[2]),
        None,
    )
    .await;
    assert_eq!(empty["items"], json!([]));
    let (_, page) = call(
        &state,
        &alice,
        "GET",
        "/v1/executions?filter=review&limit=1",
        None,
    )
    .await;
    assert_eq!(page["items"], json!([]));
    assert!(page["next_before"].is_null());
    assert!(!page.to_string().contains("PRIVATE"));
    for path in [
        "/v1/executions/decisions",
        "/v1/executions/decisions?review_only=true",
    ] {
        let (status, inbox) = call(&state, &alice, "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{inbox}");
        assert_eq!(inbox, json!({"items":[],"total":0}));
    }
    let (_, ended) = call(
        &state,
        &alice,
        "GET",
        "/v1/executions?filter=ended&limit=1",
        None,
    )
    .await;
    assert_eq!(ended["next_before"], "parent");
    let (_, second) = call(
        &state,
        &alice,
        "GET",
        "/v1/executions?filter=ended&limit=1&before=parent",
        None,
    )
    .await;
    assert_eq!(second["items"][0]["id"], "child");
    assert_eq!(second["items"][0]["incomplete"], true);
    assert!(second["next_before"].is_null());
    for q in ["limit=0", "limit=100", "filter=invalid", "user_id=other"] {
        assert_eq!(
            call(&state, &alice, "GET", &format!("/v1/executions?{q}"), None)
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
    }
    let config = std::sync::Arc::make_mut(&mut state.config);
    config.execution_records_user_ids = vec!["not-alice".to_owned()];
    for path in [detail, "/v1/executions"] {
        assert_eq!(
            call(&state, &alice, "GET", path, None).await.0,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        call(&state, &alice, "GET", "/v1/turns/parent", None)
            .await
            .0,
        StatusCode::OK
    );
}
