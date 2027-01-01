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
                    json!({"code": code, "device_name": "t", "platform": "web"}).to_string(),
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
async fn device_webhook_registration() {
    let (_dir, state, token) = setup().await;
    let (status, devices) = call(&state, Some(&token), "GET", "/v1/devices", None).await;
    assert_eq!(status, StatusCode::OK);
    let device_id = devices[0]["id"].as_str().unwrap();
    let (status, result) = call(
        &state,
        Some(&token),
        "PUT",
        &format!("/v1/devices/{device_id}/push"),
        Some(json!({"token": "https://notify.example.com/wency", "provider": "webhook"})),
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
    assert_eq!(
        stored.0.as_deref(),
        Some("https://notify.example.com/wency")
    );
    assert_eq!(stored.1.as_deref(), Some("webhook"));
}

#[tokio::test]
async fn native_push_registration_is_rejected() {
    let (_dir, state, token) = setup().await;
    let (_, devices) = call(&state, Some(&token), "GET", "/v1/devices", None).await;
    let device_id = devices[0]["id"].as_str().unwrap();
    for provider in ["apns", "fcm", "APNS", "FCM"] {
        let (status, _) = call(
            &state,
            Some(&token),
            "PUT",
            &format!("/v1/devices/{device_id}/push"),
            Some(json!({"token": "retired-token", "provider": provider})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let (_, devices) = call(&state, Some(&token), "GET", "/v1/devices", None).await;
    assert_eq!(devices[0]["has_push"], false);
}

#[tokio::test]
async fn retirement_migration_clears_native_push_and_preserves_webhooks() {
    let (_dir, state, _) = setup().await;
    for provider in [Some("apns"), Some("FCM"), None, Some("webhook")] {
        sqlx::query(
            "UPDATE devices SET push_token = 'https://notify.example.com/wency', push_provider = ?",
        )
        .bind(provider)
        .execute(&state.db)
        .await
        .unwrap();
        sqlx::raw_sql(include_str!("../migrations/0044_retire_native_push.sql"))
            .execute(&state.db)
            .await
            .unwrap();
        let stored: (Option<String>, Option<String>) =
            sqlx::query_as("SELECT push_token, push_provider FROM devices")
                .fetch_one(&state.db)
                .await
                .unwrap();
        if provider == Some("webhook") {
            assert_eq!(
                stored.0.as_deref(),
                Some("https://notify.example.com/wency")
            );
            assert_eq!(stored.1.as_deref(), Some("webhook"));
        } else {
            assert_eq!(stored, (None, None));
        }
    }
}

#[tokio::test]
async fn notifications_deliver_webhooks_without_forwarding_native_tokens() {
    use axum::{Json, Router, extract::State, routing::post};
    use personal_agent_backend::services::push;

    let (_dir, state, _) = setup().await;
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let app = Router::new()
        .route(
            "/",
            post(
                |State(sender): State<tokio::sync::mpsc::UnboundedSender<Value>>,
                 Json(body): Json<Value>| async move {
                    sender.send(body).unwrap();
                    StatusCode::NO_CONTENT
                },
            ),
        )
        .with_state(sender);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let user_id: String = sqlx::query_scalar("SELECT user_id FROM devices")
        .fetch_one(&state.db)
        .await
        .unwrap();
    let mut config = state.config.as_ref().clone();
    config.push_webhook_url = Some(url.clone());
    let payload = json!({"deep_link": "/approvals"});

    sqlx::query("UPDATE devices SET push_token = ?, push_provider = 'fcm'")
        .bind(&url)
        .execute(&state.db)
        .await
        .unwrap();
    push::notify_approval(&config, &state.db, &user_id, payload.clone()).await;
    let relay = receiver.try_recv().unwrap();
    assert_eq!(relay["targets"], json!([]));
    assert_eq!(relay["approval"], payload);
    assert!(receiver.try_recv().is_err());

    sqlx::query("UPDATE devices SET push_provider = 'webhook'")
        .execute(&state.db)
        .await
        .unwrap();
    push::notify_approval(&config, &state.db, &user_id, payload.clone()).await;
    let direct = receiver.try_recv().unwrap();
    assert!(direct["device_id"].is_string());
    assert_eq!(direct["approval"], payload);
    let relay = receiver.try_recv().unwrap();
    assert_eq!(relay["targets"], json!([]));
    assert_eq!(relay["type"], "approval.requested");
    assert!(receiver.try_recv().is_err());
    server.abort();
}

#[tokio::test]
async fn webhook_triggers_turn() {
    let (_dir, state, token) = setup().await;
    let (status, hook) = call(
        &state,
        Some(&token),
        "POST",
        "/v1/webhooks",
        Some(json!({"enabled": true,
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
        Some(json!({"enabled": true, "name": "job-hook", "job_id": job_id})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(hook["job_id"], job_id);
    let secret = hook["secret"].as_str().unwrap();
    let (blocked, _) = call(
        &state,
        None,
        "POST",
        &format!("/v1/hooks/{secret}"),
        Some(json!({"text":"paused"})),
    )
    .await;
    assert_eq!(blocked, StatusCode::CONFLICT);
    let (_, runs) = call(
        &state,
        Some(&token),
        "GET",
        &format!("/v1/jobs/{job_id}/runs"),
        None,
    )
    .await;
    assert_eq!(runs, json!([]));
    let (activated, _) = call(
        &state,
        Some(&token),
        "PATCH",
        &format!("/v1/jobs/{job_id}"),
        Some(json!({"enabled":true})),
    )
    .await;
    assert_eq!(activated, StatusCode::OK);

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
            "name": "paused-hook", "enabled":true,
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
        Some(json!({"enabled": true, "name": "paused-hook", "job_id": job_id})),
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
        Some(json!({"enabled": true,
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

#[tokio::test]
async fn admin_usage_requires_current_role_and_valid_window() {
    let (_dir, mut state, token) = setup().await;
    for gateway in [false, true] {
        std::sync::Arc::make_mut(&mut state.config).gateway_only = gateway;
        let read = |token, path| call(&state, token, "GET", path, None);
        assert_eq!(read(None, "/v1/users").await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(
            read(None, "/v1/admin/usage").await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            read(Some(&token), "/v1/admin/usage?days=8").await.0,
            StatusCode::BAD_REQUEST
        );
        for (path, days) in [("/v1/admin/usage", 7), ("/v1/admin/usage?days=30", 30)] {
            let (status, usage) = read(Some(&token), path).await;
            assert_eq!(status, StatusCode::OK, "{usage}");
            assert_eq!(usage["daily"].as_array().unwrap().len(), days);
            assert_eq!(usage["active_users"], 0);
            assert_eq!(usage["top_users"], json!([]));
        }
        let (status, all) = read(Some(&token), "/v1/admin/usage?all=true").await;
        if gateway {
            assert_eq!(status, StatusCode::OK);
            assert_eq!(all["daily"].as_array().unwrap().len(), 1);
            assert_eq!(all["daily"][0]["tokens"], 0);
            assert_eq!(all["active_users"], 0);
            assert_eq!(all["top_users"], json!([]));
        } else {
            assert_eq!(status, StatusCode::BAD_REQUEST);
        }
        assert_eq!(
            read(Some(&token), "/v1/admin/usage?all=true&days=7")
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
        sqlx::query("UPDATE users SET role='user' WHERE id='default'")
            .execute(&state.db)
            .await
            .unwrap();
        assert_eq!(
            read(Some(&token), "/v1/admin/usage").await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            read(Some(&token), "/v1/admin/usage?all=true").await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            read(Some(&token), "/v1/users").await.0,
            StatusCode::FORBIDDEN
        );
        sqlx::query("UPDATE users SET role='admin' WHERE id='default'")
            .execute(&state.db)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn admin_usage_groups_utc_days_and_counts_only_settled_inference_cost() {
    use personal_agent_backend::db::metrics::admin_usage;
    let (_dir, mut state, token) = setup().await;
    let today = chrono::NaiveDate::from_ymd_opt(2026, 1, 3).unwrap();
    sqlx::raw_sql(
        "INSERT INTO conversations(id,title,created_at,updated_at) VALUES('c','test','2025-12-20','2026-01-03');
         INSERT INTO turns(id,conversation_id,status,total_tokens,cost_usd,created_at) VALUES
         ('t1','c','completed',10,0.25,'2025-12-27T23:59:59.999Z'),
         ('t2','c','completed',15,0.25,'2025-12-28T00:00:00.000Z'),
         ('t3','c','completed',30,0.75,'2026-01-03T23:59:59.999Z'),
         ('t4','c','completed',99,0.75,'2026-01-04T00:00:00.000Z');
         INSERT INTO users(id,name,role,created_at) VALUES('other','Other','user','2025-12-20');
         INSERT INTO model_charges(id,user_id,day,amount_micros) VALUES
         ('a','other','2026-01-03',1000000),('b','other','2026-01-03',4000000),('c','default','2026-01-03',250000);
         INSERT INTO inference_requests(user_id,request_id,device_id,request_hash,charge_id,model_id,provider,model,
           status,settlement,price_input,price_output,amount_micros,token_hold,input_tokens,output_tokens,created_at) VALUES
         ('other','a','d','a','a','m','p','m','completed','settled',1,1,1000000,0,50,15,'2026-01-03T11:00:00Z'),
         ('other','b','d','b','b','m','p','m','failed','unresolved',1,1,4000000,50,2,1,'2026-01-03T12:00:00Z'),
         ('default','c','d','c','c','m','p','m','completed','adjusted',1,1,250000,0,4,6,'2026-01-03T13:00:00Z');"
    ).execute(&state.db).await.unwrap();
    let usage = admin_usage(&state.db, false, today, 7).await.unwrap();
    assert_eq!(usage.active_users, 2);
    assert_eq!(usage.daily[0].date, "2025-12-28");
    assert_eq!(usage.daily[0].tokens, 15);
    assert!(usage.daily[1..6].iter().all(|day| day.tokens == 0));
    assert_eq!(usage.daily[6].active_users, 2);
    assert_eq!(usage.daily[6].turns, 1);
    assert_eq!(usage.daily[6].tokens, 108);
    assert_eq!(usage.daily[6].cost_usd, 2.0);
    assert_eq!(usage.top_users[0].name, "Other");
    assert_eq!(usage.top_users[0].tokens, 68);
    assert_eq!(usage.top_users[1].tokens, 55);
    let gateway = admin_usage(&state.db, true, today, 7).await.unwrap();
    assert_eq!(gateway.daily[0].tokens, 0);
    assert_eq!(gateway.daily[6].turns, 0);
    assert_eq!(gateway.daily[6].requests, 3);
    assert_eq!(gateway.daily[6].tokens, 78);
    assert_eq!(gateway.daily[6].cost_usd, 1.25);
    let all = personal_agent_backend::db::metrics::gateway_usage_all(
        &state.db,
        today + chrono::Days::new(400),
    )
    .await
    .unwrap();
    assert_eq!(all.daily.len(), 401);
    assert_eq!(all.daily[0].tokens, 78);
    assert_eq!(all.daily[0].cost_usd, 1.25);
    assert_eq!(all.daily[400].requests, 0);
    assert_eq!(all.active_users, 2);
    assert_eq!(all.top_users[0].tokens, 68);
    for gateway in [false, true] {
        std::sync::Arc::make_mut(&mut state.config).gateway_only = gateway;
        let (status, list) = call(&state, Some(&token), "GET", "/v1/users", None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        let users = list["users"].as_array().unwrap();
        let account = |id: &str| users.iter().find(|user| user["id"] == id).unwrap();
        assert_eq!(account("default")["tokens"], if gateway { 10 } else { 164 });
        assert_eq!(
            account("default")["cost_usd"],
            if gateway { 0.25 } else { 2.25 }
        );
        assert_eq!(account("other")["tokens"], 68);
        assert_eq!(account("other")["cost_usd"], 1.0);
    }
}

#[tokio::test]
async fn admin_usage_lists_current_storage_once_per_user_and_includes_empty_accounts() {
    let (_dir, state, token) = setup().await;
    sqlx::raw_sql(
        "INSERT INTO users(id,name,role,created_at,disabled_at) VALUES
         ('other','Other','user','2026-01-02','2026-01-10'),('empty','Empty','user','2026-01-03',NULL);
         INSERT INTO files(id,user_id,sha256,name,mime,size,path,created_at) VALUES
         ('a','default','one','a','text/plain',48,'a','2026-01-01'),
         ('b','default','one','b','text/plain',48,'b','2026-01-02'),
         ('c','other','one','c','text/plain',48,'c','2026-01-03'),
         ('d','other','two','d','text/plain',64,'d','2026-01-04');
         INSERT INTO conversations(id,title,created_at,updated_at) VALUES('c','test','2025-12-20','2026-01-03');
         INSERT INTO turns(id,conversation_id,status,total_tokens,cost_usd,created_at) VALUES
         ('t1','c','completed',10,0.25,'2025-12-27'),('t2','c','completed',15,0.25,'2025-12-28');"
    ).execute(&state.db).await.unwrap();
    let (status, list) = call(&state, Some(&token), "GET", "/v1/users", None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let users = list["users"].as_array().unwrap();
    assert_eq!(users.len(), 3);
    for (id, tokens, cost, size) in [
        ("default", 25, 0.5, 48),
        ("other", 0, 0.0, 112),
        ("empty", 0, 0.0, 0),
    ] {
        let user = users.iter().find(|u| u["id"] == id).unwrap();
        assert!(user.get("password_hash").is_none());
        assert_eq!(user["tokens"], tokens);
        assert_eq!(user["cost_usd"], cost);
        assert_eq!(user["files_bytes"], size);
        assert_eq!(
            personal_agent_backend::db::files::used_bytes(&state.db, id)
                .await
                .unwrap(),
            size
        );
    }
}

#[tokio::test]
async fn admin_usage_limits_ranking_without_truncating_site_totals() {
    use personal_agent_backend::db::metrics::admin_usage;
    let (_dir, state, _) = setup().await;
    let today = chrono::NaiveDate::from_ymd_opt(2026, 1, 31).unwrap();
    for (i, tokens) in [10, 50, 30, 0, 60, 20, 50].iter().enumerate() {
        let user = format!("account-{i}");
        sqlx::query("INSERT INTO users(id,name,role,created_at) VALUES(?1,?1,'user','2026-01-01')")
            .bind(&user)
            .execute(&state.db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO conversations(id,user_id,title,created_at,updated_at) VALUES(?1,?1,'test','2026-01-01','2026-01-31')")
            .bind(&user)
            .execute(&state.db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO turns(id,conversation_id,user_id,status,total_tokens,created_at) VALUES(?1,?1,?1,'completed',?2,'2026-01-20T00:00:00Z')")
            .bind(&user)
            .bind(tokens)
            .execute(&state.db)
            .await
            .unwrap();
    }
    let week = admin_usage(&state.db, false, today, 7).await.unwrap();
    assert!(week.top_users.is_empty());
    let month = admin_usage(&state.db, false, today, 30).await.unwrap();
    assert_eq!(month.active_users, 7);
    assert_eq!(month.daily.iter().map(|day| day.tokens).sum::<i64>(), 220);
    assert_eq!(
        month
            .top_users
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        [
            "account-4",
            "account-1",
            "account-6",
            "account-2",
            "account-5"
        ]
    );
}

#[tokio::test]
async fn user_quotas_are_individual_validated_and_reversible() {
    for gateway in [false, true] {
        let (_dir, mut state, token) = setup().await;
        let config = std::sync::Arc::make_mut(&mut state.config);
        config.gateway_only = gateway;
        config.max_concurrent_turns_per_user = 3;
        config.user_storage_quota_bytes = 1024;
        sqlx::query("INSERT INTO users(id,name,created_at) VALUES('other','Other','2027-01-01')")
            .execute(&state.db)
            .await
            .unwrap();
        let update = |body| call(&state, Some(&token), "PATCH", "/v1/users/other", Some(body));
        let read = |path| call(&state, Some(&token), "GET", path, None);
        let inherited = json!({"concurrency":null,"storage_bytes":null});
        let custom = json!({"concurrency":64,"storage_bytes":0});
        let (status, saved) = update(json!({"quota":custom})).await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert_eq!(saved["changes"]["quota"], custom);
        for input in [
            json!({"quota":{"concurrency":0,"storage_bytes":null}}),
            json!({"quota":{"concurrency":65,"storage_bytes":0}}),
            json!({"quota":{"concurrency":1,"storage_bytes":-1}}),
            json!({"quota":{"concurrency":1,"storage_bytes":1000000000000001i64}}),
            json!({"quota":{"concurrency":null}}),
            json!({"quota":{"concurrency":null,"storage_bytes":0,"other":0}}),
            json!({"quota":inherited,"disabled":true}),
        ] {
            let (status, _) = update(input.clone()).await;
            assert!(
                matches!(
                    status,
                    StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY
                ),
                "{input}: {status}"
            );
        }
        let (status, list) = read("/v1/users").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            list["default_quota"],
            json!({"concurrency":3,"storage_bytes":1024})
        );
        let users = list["users"].as_array().unwrap();
        assert_eq!(users.len(), 2);
        for user in users {
            assert_eq!(
                user["quota"],
                if user["id"] == "default" {
                    &inherited
                } else {
                    &custom
                }
                .clone()
            );
            assert!(user["disabled_at"].is_null());
        }
        assert_eq!(read("/v1/users/other/resources").await.1["files_limit"], 0);
        assert_eq!(
            read("/v1/users/default/resources").await.1["files_limit"],
            1024
        );
        for (quota, expected) in [
            (json!({"concurrency":null,"storage_bytes":500}), 500),
            (json!({"concurrency":2,"storage_bytes":null}), 1024),
            (inherited.clone(), 1024),
        ] {
            let (status, saved) = update(json!({"quota":quota})).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(saved["changes"]["quota"], quota);
            assert_eq!(
                read("/v1/users/other/resources").await.1["files_limit"],
                expected
            );
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM user_quotas")
                .fetch_one(&state.db)
                .await
                .unwrap(),
            0
        );
        sqlx::query("UPDATE users SET role='user' WHERE id='default'")
            .execute(&state.db)
            .await
            .unwrap();
        assert_eq!(
            update(json!({"quota":custom})).await.0,
            StatusCode::FORBIDDEN
        );
    }
}
