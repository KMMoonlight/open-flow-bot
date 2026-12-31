use std::net::SocketAddr;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::config::Config;
use personal_agent_backend::routes;
use personal_agent_backend::services::pairing::create_pairing_code;
use personal_agent_backend::state::{AppState, build_state};

async fn mock_executor() -> SocketAddr {
    async fn exec(Json(body): Json<Value>) -> Json<Value> {
        let command = body["command"].as_str().unwrap_or_default();
        Json(json!({
            "exit_code": 0,
            "stdout": format!("cron-ok\ncommand:{command}\n"),
            "stderr": "",
            "timed_out": false,
            "truncated": false
        }))
    }
    async fn health() -> Json<Value> {
        Json(json!({"status": "ok"}))
    }
    let app = Router::new()
        .route("/exec", post(exec))
        .route("/health", get(health));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    addr
}

async fn setup() -> (TempDir, AppState, String) {
    setup_with_executor("http://127.0.0.1:9").await
}

async fn setup_with_executor(executor_url: &str) -> (TempDir, AppState, String) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    config.executor_url = executor_url.into();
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
    assert_eq!(job["enabled"], false);
    assert!(job["next_run_at"].is_null());
    let (_, active) = call(
        &state,
        &token,
        "PATCH",
        &format!("/v1/jobs/{}", job["id"].as_str().unwrap()),
        Some(json!({"enabled":true})),
    )
    .await;
    assert!(active["next_run_at"].is_string());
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
    let (status, history) = call(&state, &token, "GET", "/v1/job-runs", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(history["items"][0]["job_name"], "one shot");
    assert!(run["run"]["turn_id"].is_string());
    assert_eq!(history["items"][0]["run"]["turn_id"], run["run"]["turn_id"]);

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
async fn job_history_scopes_filters_and_pages_across_equal_timestamps() {
    let (_dir, state, token) = setup().await;
    for name in ["alpha", "beta", "private"] {
        sqlx::query(
            "INSERT INTO jobs(id,name,schedule,kind,timezone,prompt,created_at,updated_at,user_id)
             VALUES(?1,?1,'every 1h','interval','UTC','hidden','2026-01-01','2026-01-01',?2)",
        )
        .bind(name)
        .bind(if name == "private" {
            "other"
        } else {
            "default"
        })
        .execute(&state.db)
        .await
        .unwrap();
    }
    for i in 0..23 {
        let job = match i {
            22 => "private",
            21 => "beta",
            _ => "alpha",
        };
        sqlx::query(
            "INSERT INTO job_runs(id,job_id,status,started_at,output)
             VALUES(?,?,'completed','2026-01-01T02:00:00Z','ok')",
        )
        .bind(format!("run-{i:02}"))
        .bind(job)
        .execute(&state.db)
        .await
        .unwrap();
    }
    let get = async |query: &str| {
        let (status, page) =
            call(&state, &token, "GET", &format!("/v1/job-runs{query}"), None).await;
        assert_eq!(status, StatusCode::OK);
        page
    };
    let page = get("").await;
    assert_eq!(page["items"].as_array().unwrap().len(), 20);
    assert_eq!(page["items"][0]["job_name"], "beta");
    assert_eq!(page["next_before"], "run-02");
    assert!(!page.to_string().contains("hidden"));
    let older = get("?before=run-02").await;
    assert_eq!(older["items"].as_array().unwrap().len(), 2);
    assert_eq!(older["items"][0]["run"]["id"], "run-01");
    assert!(older["next_before"].is_null());
    let filtered = get("?job_id=alpha").await;
    assert_eq!(filtered["next_before"], "run-01");
    assert_eq!(filtered["items"][0]["job_name"], "alpha");
    for query in [
        "?job_id=private",
        "?before=run-22",
        "?job_id=alpha&before=run-21",
    ] {
        assert_eq!(get(query).await, json!({"items":[],"next_before":null}));
    }
}

#[tokio::test]
async fn job_prompt_expands_context_references() {
    let (_dir, state, token) = setup().await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "refs",
            "schedule": "in 1h",
            "prompt": "@notes.md summarize"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{job}");
    let job_id = job["id"].as_str().unwrap();

    let (status, run) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/jobs/{job_id}/run"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{run}");
    assert_eq!(run["run"]["status"], "completed", "{run}");

    let conversation_id: String = sqlx::query_scalar(
        "SELECT id FROM conversations WHERE title LIKE 'refs%' ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&state.db)
    .await
    .unwrap();
    let content: String = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'user' ORDER BY seq LIMIT 1",
    )
    .bind(&conversation_id)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert!(content.starts_with("@notes.md summarize"), "{content}");
    assert!(content.contains("<context-references"), "{content}");
    assert!(content.contains("target=\"notes.md\""), "{content}");
}

#[tokio::test]
async fn no_agent_job_runs_command_without_a_turn() {
    let addr = mock_executor().await;
    let (_dir, state, token) = setup_with_executor(&format!("http://{addr}")).await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "script only",
            "schedule": "every 1h",
            "command": "echo cron"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(job["command"], "echo cron");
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
    assert!(run["run"]["turn_id"].is_null());
    assert!(run["run"]["output"].as_str().unwrap().contains("cron-ok"));
    let (_, conversations) = call(&state, &token, "GET", "/v1/conversations", None).await;
    assert_eq!(conversations.as_array().unwrap().len(), 0);

    let (status, _) = call(
        &state,
        &token,
        "PATCH",
        &format!("/v1/jobs/{job_id}"),
        Some(json!({"command": "", "prompt": "/echo back"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, fresh) = call(&state, &token, "GET", &format!("/v1/jobs/{job_id}"), None).await;
    assert!(fresh["command"].is_null());
}

#[tokio::test]
async fn no_agent_job_blocks_hardline_commands() {
    let addr = mock_executor().await;
    let (_dir, state, token) = setup_with_executor(&format!("http://{addr}")).await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "unsafe",
            "schedule": "every 1h",
            "command": "rm -rf /"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, run) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/jobs/{}/run", job["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(run["run"]["status"], "failed");
    assert!(
        run["run"]["error"]
            .as_str()
            .unwrap()
            .contains("hardline policy")
    );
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
async fn frequent_jobs_respect_the_users_daily_token_budget() {
    let (_dir, state, token) = setup().await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({"name":"frequent","enabled":true,"schedule":"every 1m","prompt":"/echo ok"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{job}");
    let id = job["id"].as_str().unwrap();
    for (limit, expected) in [(1, "completed"), (1, "failed"), (100_000, "completed")] {
        let (status, settings) = call(
            &state,
            &token,
            "PUT",
            "/v1/settings",
            Some(json!({"values":{"daily_token_budget":limit}})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{settings}");
        sqlx::query("UPDATE jobs SET next_run_at = '2000-01-01T00:00:00.000Z' WHERE id = ?")
            .bind(id)
            .execute(&state.db)
            .await
            .unwrap();
        let runs = state.scheduler.tick().await.unwrap();
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!(runs[0]["status"], expected, "{runs:?}");
        if expected == "failed" {
            let turn_id = runs[0]["turn_id"].as_str().unwrap();
            let (_, turn) =
                call(&state, &token, "GET", &format!("/v1/turns/{turn_id}"), None).await;
            assert_eq!(turn["error"], "daily token budget exceeded", "{turn}");
        }
    }
}

#[tokio::test]
async fn scheduler_tick_runs_due_job() {
    let (_dir, state, token) = setup().await;
    let (_, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({"enabled": true,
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
async fn scheduler_catches_up_missed_runs_within_budget() {
    let addr = mock_executor().await;
    let (_dir, state, token) = setup_with_executor(&format!("http://{addr}")).await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({"enabled": true,
            "name": "catch up",
            "schedule": "every 1m",
            "command": "echo cron",
            "catch_up_max": 2
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(job["catch_up_max"], 2);
    let job_id = job["id"].as_str().unwrap().to_string();
    let missed = (chrono::Utc::now() - chrono::Duration::minutes(10))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sqlx::query("UPDATE jobs SET next_run_at = ? WHERE id = ?")
        .bind(&missed)
        .bind(&job_id)
        .execute(&state.db)
        .await
        .unwrap();

    let runs = state.scheduler.tick().await.unwrap();
    assert_eq!(runs.len(), 2, "budget should cap catch-up runs: {runs:?}");
    assert!(runs.iter().all(|run| run["status"] == "completed"));

    let (_, fresh) = call(&state, &token, "GET", &format!("/v1/jobs/{job_id}"), None).await;
    assert_eq!(fresh["retry_count"], 0);
    let next = chrono::DateTime::parse_from_rfc3339(fresh["next_run_at"].as_str().unwrap())
        .unwrap()
        .with_timezone(&chrono::Utc);
    assert!(
        next > chrono::Utc::now(),
        "remaining missed slots should be skipped, next_run_at={}",
        fresh["next_run_at"]
    );

    let (_, ledger) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/jobs/{job_id}/runs"),
        None,
    )
    .await;
    assert_eq!(ledger.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn scheduler_runs_once_without_catch_up_budget() {
    let (_dir, state, token) = setup().await;
    let (_, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({"enabled": true,
            "name": "no catch up",
            "schedule": "every 1h",
            "prompt": "/echo tick"
        })),
    )
    .await;
    let job_id = job["id"].as_str().unwrap().to_string();
    let missed = (chrono::Utc::now() - chrono::Duration::days(3))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sqlx::query("UPDATE jobs SET next_run_at = ? WHERE id = ?")
        .bind(&missed)
        .bind(&job_id)
        .execute(&state.db)
        .await
        .unwrap();

    let runs = state.scheduler.tick().await.unwrap();
    assert_eq!(runs.len(), 1, "catch_up_max=0 keeps a single run: {runs:?}");
    assert_eq!(runs[0]["status"], "completed");

    let (_, fresh) = call(&state, &token, "GET", &format!("/v1/jobs/{job_id}"), None).await;
    let next = chrono::DateTime::parse_from_rfc3339(fresh["next_run_at"].as_str().unwrap())
        .unwrap()
        .with_timezone(&chrono::Utc);
    assert!(next > chrono::Utc::now());
}

#[tokio::test]
async fn scheduler_stops_catch_up_after_a_failure() {
    let addr = mock_executor().await;
    let (_dir, state, token) = setup_with_executor(&format!("http://{addr}")).await;
    let (_, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({"enabled": true,
            "name": "catch up fails",
            "schedule": "every 1m",
            "command": "rm -rf /",
            "catch_up_max": 3
        })),
    )
    .await;
    let job_id = job["id"].as_str().unwrap().to_string();
    let missed = (chrono::Utc::now() - chrono::Duration::minutes(10))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sqlx::query("UPDATE jobs SET next_run_at = ? WHERE id = ?")
        .bind(&missed)
        .bind(&job_id)
        .execute(&state.db)
        .await
        .unwrap();

    let runs = state.scheduler.tick().await.unwrap();
    assert_eq!(runs.len(), 1, "failure should stop catch-up: {runs:?}");
    assert_eq!(runs[0]["status"], "failed");
}

#[tokio::test]
async fn scheduler_pause_skips_due_jobs_until_resumed() {
    let (_dir, state, token) = setup().await;
    let (_, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({"enabled": true,
            "name": "pausable",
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

    let (status, settings) = call(
        &state,
        &token,
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"scheduler_paused": true}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settings["scheduler_paused"], true);

    let runs = state.scheduler.tick().await.unwrap();
    assert!(
        runs.is_empty(),
        "paused scheduler must not run jobs: {runs:?}"
    );
    let (_, fresh) = call(&state, &token, "GET", &format!("/v1/jobs/{job_id}"), None).await;
    assert_eq!(fresh["enabled"], true);
    assert_eq!(fresh["next_run_at"], "2000-01-01T00:00:00.000Z");

    let (status, settings) = call(
        &state,
        &token,
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"scheduler_paused": false}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settings["scheduler_paused"], false);

    let runs = state.scheduler.tick().await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["status"], "completed");
}

#[tokio::test]
async fn no_agent_job_respects_command_denylist() {
    let (_dir, state, token) = setup().await;
    let (status, _) = call(
        &state,
        &token,
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"deny_commands": ["*echo cron*"]}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({"enabled": true,
            "name": "denied script",
            "schedule": "every 1h",
            "command": "echo cron"
        })),
    )
    .await;
    let (status, run) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/jobs/{}/run", job["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(run["run"]["status"], "failed");
    assert!(
        run["run"]["error"]
            .as_str()
            .unwrap_or_default()
            .contains("denylist")
    );
}

#[tokio::test]
async fn webhook_payload_reaches_no_agent_job_environment() {
    let addr = mock_executor().await;
    let (_dir, state, token) = setup_with_executor(&format!("http://{addr}")).await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({"enabled": true,
            "name": "hooked script",
            "schedule": "every 1h",
            "command": "echo cron"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let job_id = job["id"].as_str().unwrap();

    let (status, hook) = call(
        &state,
        &token,
        "POST",
        "/v1/webhooks",
        Some(json!({"enabled": true, "name": "script-hook", "job_id": job_id})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let secret = hook["secret"].as_str().unwrap();

    let (status, result) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/hooks/{secret}"),
        Some(json!({"text": "go", "count": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["run"]["status"], "completed");
    let output = result["run"]["output"].as_str().unwrap_or_default();
    assert!(
        output.contains("WEBHOOK_PAYLOAD=") && output.contains("\"text\":\"go\""),
        "payload should be exported to the command: {output}"
    );
}

#[tokio::test]
async fn job_legacy_cancel_pauses_without_rewriting_last_result() {
    let (_dir, state, token) = setup().await;
    let (status, _) = call(
        &state,
        &token,
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"max_steps": 1}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({"enabled": true,
            "name": "retry",
            "schedule": "in 1h",
            "prompt": "/tool-search read",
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
    assert_eq!(cancelled["last_status"], "retrying");
    assert!(cancelled["next_run_at"].is_null());
}

#[tokio::test]
async fn stop_scheduled_run_preserves_next_trigger_and_history() {
    let (started, mut received) = tokio::sync::mpsc::channel(1);
    let app = Router::new().route(
        "/exec",
        post(move || {
            let started = started.clone();
            async move {
                if started.send(()).await.is_ok() {
                    std::future::pending::<()>().await;
                }
                Json(json!({"exit_code":0,"stdout":"done","stderr":"","timed_out":false}))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (_dir, state, token) = setup_with_executor(&format!("http://{addr}")).await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(
            json!({"enabled":true, "name":"report", "schedule":"every 1h",
            "command":"echo done", "max_retries":2, "catch_up_max":3}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = job["id"].as_str().unwrap();
    let path = format!("/v1/jobs/{id}");
    let due = || {
        sqlx::query("UPDATE jobs SET next_run_at = ? WHERE id = ?")
            .bind((chrono::Utc::now() - chrono::Duration::hours(4)).to_rfc3339())
            .bind(id)
            .execute(&state.db)
    };
    due().await.unwrap();
    let scheduler = state.scheduler.clone();
    let tick = tokio::spawn(async move { scheduler.tick().await.unwrap() });
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), received.recv())
            .await
            .unwrap(),
        Some(())
    );
    drop(received);
    let (_, running) = call(&state, &token, "GET", &path, None).await;
    let run_id = running["active_run_id"].as_str().unwrap();
    let stop = format!("{path}/runs/{run_id}/stop");
    let (status, _) = call(
        &state,
        &token,
        "POST",
        &format!("{path}/runs/stale/stop"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = tokio::time::timeout(
        Duration::from_secs(5),
        call(&state, &token, "POST", &stop, None),
    )
    .await
    .unwrap();
    assert_eq!(status, StatusCode::NO_CONTENT);
    let runs = tick.await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["status"], "cancelled");
    let (_, after) = call(&state, &token, "GET", &path, None).await;
    assert!(after["active_run_id"].is_null());
    assert_eq!(after["enabled"], true);
    assert_eq!(after["retry_count"], 0);
    assert_eq!(after["last_status"], "cancelled");
    let next =
        chrono::DateTime::parse_from_rfc3339(after["next_run_at"].as_str().unwrap()).unwrap();
    assert!(next > chrono::Utc::now());
    assert!(state.scheduler.tick().await.unwrap().is_empty());
    assert_eq!(
        call(&state, &token, "POST", &stop, None).await.0,
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE jobs SET next_run_at = ? WHERE id = ?")
        .bind((chrono::Utc::now() - chrono::Duration::seconds(1)).to_rfc3339())
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    let next_runs = state.scheduler.tick().await.unwrap();
    assert_eq!(next_runs.len(), 1);
    assert_eq!(next_runs[0]["status"], "completed");
    let (_, ledger) = call(&state, &token, "GET", &format!("{path}/runs"), None).await;
    assert_eq!(ledger.as_array().unwrap().len(), 2);
    assert_eq!(ledger[1]["id"], run_id);
    assert_eq!(ledger[1]["status"], "cancelled");
    server.abort();
}
