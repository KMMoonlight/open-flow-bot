use axum::{
    body::Body,
    http::{Request, StatusCode},
    response::Response,
};
use http_body_util::BodyExt;
use personal_agent_backend::{
    agent::{
        providers::Provider,
        types::{Message, ProviderEvent},
    },
    config::Config,
    db, routes,
    services::pairing::create_pairing_code,
    state::{AppState, build_state},
};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tempfile::TempDir;
use tokio::sync::{Notify, mpsc};
use tower::ServiceExt;

const REQUESTS: &str = "/v1/inference/requests";

async fn request(s: &AppState, token: &str, uri: &str, body: Option<Value>) -> Response {
    let req = Request::builder()
        .method(if body.is_some() { "POST" } else { "GET" })
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
        .unwrap();
    routes::app(s.clone()).oneshot(req).await.unwrap()
}
async fn data(r: Response) -> String {
    let b = tokio::time::timeout(Duration::from_secs(6), r.into_body().collect())
        .await
        .unwrap()
        .unwrap()
        .to_bytes();
    String::from_utf8(b.to_vec()).unwrap()
}
async fn body(r: Response) -> Value {
    let status = r.status();
    let text = data(r).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    serde_json::from_str(&text).unwrap()
}
async fn events(r: Response) -> Vec<Value> {
    let status = r.status();
    let text = data(r).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let result: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect();
    assert!(!result.is_empty(), "{text}");
    for (i, e) in result.iter().enumerate() {
        assert_eq!(e["seq"], i + 1);
        assert_eq!(e["request_id"], result[0]["request_id"]);
    }
    assert_eq!(result[0]["type"], "accepted");
    result
}
async fn pair(s: &AppState) -> String {
    let code = create_pairing_code(&s.db, 10).await.unwrap();
    let v = body(
        request(
            s,
            "",
            "/v1/pair",
            Some(json!({"code":code,"device_name":"test","platform":"macos"})),
        )
        .await,
    )
    .await;
    v["token"].as_str().unwrap().into()
}

async fn setup() -> (TempDir, AppState, String) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.model_provider = "mock".into();
    config.gateway_only = true;
    config.openai_api_key = None;
    config.openai_key_pool.clear();
    config.max_concurrent_turns_per_user = 1;
    let s = build_state(config).await.unwrap();
    let token = pair(&s).await;
    (dir, s, token)
}

fn payload(id: &str, text: &str) -> Value {
    json!({"protocol":1,"request_id":id,"purpose":"interactive","model_id":"mock/mock-1","messages":[{"role":"user","content":text}],"tools":[]})
}

async fn count(s: &AppState, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
        .fetch_one(&s.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn empty_tools_never_creates_a_server_turn() {
    let (_dir, s, t) = setup().await;
    let models = body(request(&s, &t, "/v1/inference/models", None).await).await;
    assert_eq!(models["protocol"], 1);
    assert_eq!(models["options"][0]["model_id"], "mock/mock-1");
    assert!(!models.to_string().contains("api_key"));
    let conversations = count(&s, "conversations").await;
    let messages = count(&s, "messages").await;
    let turns = count(&s, "turns").await;
    let p = payload("req1", "/echo private-output");
    let stream = events(request(&s, &t, REQUESTS, Some(p.clone())).await).await;
    assert_eq!(stream.last().unwrap()["type"], "done");
    let text: String = stream.iter().filter_map(|e| e["text"].as_str()).collect();
    assert_eq!(text, "private-output");
    assert!(stream.iter().any(|event| event["type"] == "usage"));
    let receipt = body(request(&s, &t, "/v1/inference/requests/req1", None).await).await;
    assert_eq!(receipt["settlement"], "settled");
    assert_eq!(receipt["status"], "completed");
    assert!(!receipt.to_string().contains("private-output"));
    assert_eq!(
        body(request(&s, &t, REQUESTS, Some(p)).await).await,
        receipt
    );
    assert_eq!(
        request(&s, &t, REQUESTS, Some(payload("req1", "different")))
            .await
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(count(&s, "conversations").await, conversations);
    assert_eq!(count(&s, "messages").await, messages);
    assert_eq!(count(&s, "turns").await, turns);
    assert_eq!(count(&s, "model_charges").await, 1);
    assert_eq!(count(&s, "inference_requests").await, 1);
}

#[tokio::test]
async fn only_declared_tool_calls_are_streamed_without_execution() {
    let (_dir, s, t) = setup().await;
    let mut p = payload("withtool", "/direct-call check_rows {\"number\":4}");
    p["tools"] = json!([{"type":"function","function":{"name":"check_rows","parameters":{"type":"object"}}}]);
    let stream = events(request(&s, &t, REQUESTS, Some(p)).await).await;
    assert_eq!(stream[1]["type"], "tool_calls");
    assert_eq!(stream[1]["calls"][0]["arguments"]["number"], 4);
    assert_eq!(stream[1]["calls"][0]["raw_arguments"], "{\"number\":4}");
    assert_eq!(stream.last().unwrap()["type"], "done");
    let p = payload("undeclared", "/shell echo hi");
    let stream = events(request(&s, &t, REQUESTS, Some(p)).await).await;
    assert!(!stream.iter().any(|event| event["type"] == "tool_calls"));
    assert_eq!(stream.last().unwrap()["type"], "error");
    assert_eq!(count(&s, "turns").await, 0);
}

#[derive(Default)]
struct Meter {
    calls: AtomicUsize,
    start: Notify,
    release: Notify,
}

#[async_trait::async_trait]
impl Provider for Meter {
    async fn stream(
        &self,
        messages: Vec<Message>,
        _: Vec<Value>,
        _: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.start.notify_one();
        match messages[0].content.as_str() {
            "hold" => self.release.notified().await,
            "fail" => anyhow::bail!("api-key=private_secret"),
            _ => (),
        }
        tx.send(ProviderEvent::Text("output".into())).await?;
        tx.send(ProviderEvent::Usage {
            input_tokens: 11,
            output_tokens: 17,
        })
        .await?;
        tx.send(ProviderEvent::Done).await?;
        Ok(())
    }
}

fn metered(s: &AppState) -> Arc<Meter> {
    let meter = Arc::new(Meter::default());
    s.runtime
        .providers
        .register("meter", meter.clone(), Some("test".into()));
    meter
}

fn upstream(id: &str, text: &str) -> Value {
    let mut p = payload(id, text);
    p["model_id"] = json!("meter/test");
    p
}

async fn await_started(r: &Response, m: &Meter) {
    assert_eq!(r.status(), StatusCode::OK);
    tokio::time::timeout(Duration::from_secs(4), m.start.notified())
        .await
        .unwrap();
}

#[tokio::test]
async fn repeated_request_and_client_disconnect_charge_once() {
    let (_dir, s, t) = setup().await;
    let m = metered(&s);
    let p = upstream("inflight", "hold");
    let first = request(&s, &t, REQUESTS, Some(p.clone())).await;
    await_started(&first, &m).await;
    let again = body(request(&s, &t, REQUESTS, Some(p.clone())).await).await;
    assert_eq!(again["status"], "running");
    assert_eq!(
        request(&s, &t, REQUESTS, Some(upstream("new", "hold")))
            .await
            .status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    drop(first);
    m.release.notify_one();
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let state: String = sqlx::query_scalar(
                "SELECT status FROM inference_requests WHERE request_id='inflight'",
            )
            .fetch_one(&s.db)
            .await
            .unwrap();
            if state != "running" {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let receipt = body(request(&s, &t, REQUESTS, Some(p)).await).await;
    assert_eq!(receipt["status"], "completed");
    assert_eq!(receipt["input_tokens"], 11);
    assert_eq!(receipt["output_tokens"], 17);
    assert_eq!(receipt["estimated"], false);
    assert_eq!(receipt["settlement"], "settled");
    assert_eq!(m.calls.load(Ordering::SeqCst), 1);
    assert_eq!(count(&s, "model_charges").await, 1);
    assert_eq!(
        db::turns::tokens_since(&s.db, "default", "1970-01-01")
            .await
            .unwrap(),
        28
    );
    assert_eq!(
        db::turns::totals_for_user(&s.db, "default")
            .await
            .unwrap()
            .0,
        28
    );
    assert_eq!(db::turns::totals_all(&s.db).await.unwrap().0, 28);
}

#[tokio::test]
async fn cancellation_is_device_bound_and_unknown_usage_needs_admin() {
    let (_dir, s, t) = setup().await;
    let other = pair(&s).await;
    let m = metered(&s);
    let r = request(&s, &t, REQUESTS, Some(upstream("cancel", "hold"))).await;
    await_started(&r, &m).await;
    let cancel = "/v1/inference/requests/cancel/cancel";
    assert_eq!(
        request(&s, &other, cancel, Some(json!({}))).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&s, &other, "/v1/inference/requests/cancel", None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    let result = body(request(&s, &t, cancel, Some(json!({}))).await).await;
    assert_eq!(result["cancel_requested"], true);
    assert_eq!(events(r).await.last().unwrap()["code"], "cancelled");
    let result = body(request(&s, &t, cancel, Some(json!({}))).await).await;
    assert_eq!(result["status"], "cancelled");
    assert_eq!(result["settlement"], "unresolved");
    let rows = body(request(&s, &t, "/v1/inference/unresolved", None).await).await;
    assert_eq!(rows[0]["request_id"], "cancel");
    assert!(rows[0]["review_due_at"].is_string());
    let adjustment =
        json!({"user_id":"default","request_id":"cancel","input_tokens":10,"output_tokens":5});
    let receipt =
        body(request(&s, &t, "/v1/inference/settle", Some(adjustment.clone())).await).await;
    assert_eq!(receipt["settlement"], "adjusted");
    assert_eq!(receipt["adjusted_by"], "default");
    assert_eq!(
        db::turns::tokens_since(&s.db, "default", "1970-01-01")
            .await
            .unwrap(),
        15
    );
    assert_eq!(
        request(&s, &t, "/v1/inference/settle", Some(adjustment))
            .await
            .status(),
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn provider_error_is_scrubbed_and_recovery_does_not_replay() {
    let (_dir, s, t) = setup().await;
    let meter = metered(&s);
    let failed = request(&s, &t, REQUESTS, Some(upstream("failure", "fail"))).await;
    let e = events(failed).await;
    assert_eq!(e.last().unwrap()["type"], "error");
    assert!(!json!(e).to_string().contains("private_secret"));
    sqlx::query(
        "UPDATE inference_requests SET status='running',settlement='reserved',finished_at=NULL",
    )
    .execute(&s.db)
    .await
    .unwrap();
    routes::inference::recover(&s.db).await.unwrap();
    let result = body(request(&s, &t, REQUESTS, Some(upstream("failure", "fail"))).await).await;
    assert_eq!(result["status"], "interrupted");
    assert_eq!(result["settlement"], "unresolved");
    assert_eq!(meter.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn reject_invalid_or_oversized_requests_before_reserving() {
    let (_dir, s, t) = setup().await;
    let meter = metered(&s);
    let p = upstream("invalid", "x");
    assert_eq!(
        request(&s, "bad_token", REQUESTS, Some(p.clone()))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    for (key, value, code) in [
        ("protocol", json!(44), StatusCode::CONFLICT),
        ("model_id", json!("unknown/test"), StatusCode::FORBIDDEN),
        (
            "options",
            json!({"max_output_tokens":99999999}),
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
        (
            "url",
            json!("https://example.invalid"),
            StatusCode::BAD_REQUEST,
        ),
        ("assignment_id", json!("id"), StatusCode::BAD_REQUEST),
        ("purpose", json!("group"), StatusCode::FORBIDDEN),
        (
            "messages",
            json!([{"role":"user","image_url":"file:///example"}]),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let mut invalid = p.clone();
        invalid[key] = value;
        assert_eq!(
            request(&s, &t, REQUESTS, Some(invalid)).await.status(),
            code,
            "{key}"
        );
    }
    let mut group = p.clone();
    group["purpose"] = json!("group");
    group["assignment_id"] = json!("id");
    group["lease_version"] = json!(1);
    group["tools"] = json!([{"type":"function","function":{"name":"shell","parameters":{}}}]);
    assert_eq!(
        request(&s, &t, REQUESTS, Some(group)).await.status(),
        StatusCode::FORBIDDEN
    );
    db::settings::set(&s.db, "default", "daily_token_budget", "16")
        .await
        .unwrap();
    assert_eq!(
        request(&s, &t, REQUESTS, Some(p)).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(meter.calls.load(Ordering::SeqCst), 0);
    assert_eq!(count(&s, "inference_requests").await, 0);
    assert_eq!(count(&s, "model_charges").await, 0);
}

#[tokio::test]
async fn user_quota_applies_to_new_inference_without_interrupting_existing_requests() {
    let (_dir, state, token) = setup().await;
    let meter = metered(&state);
    let send = |id, text| request(&state, &token, REQUESTS, Some(upstream(id, text)));
    let first = send("active", "hold").await;
    await_started(&first, &meter).await;
    assert_eq!(
        send("full", "test").await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    let quota = |concurrency| {
        db::account_limits::set_quota(
            &state.db,
            "default",
            db::account_limits::UserQuota {
                concurrency,
                storage_bytes: None,
            },
        )
    };
    quota(Some(2)).await.unwrap();
    let second = send("allowed", "test").await;
    await_started(&second, &meter).await;
    second.into_body().collect().await.unwrap();
    quota(None).await.unwrap();
    assert_eq!(
        send("reset", "test").await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    meter.release.notify_one();
    first.into_body().collect().await.unwrap();
    assert_eq!(meter.calls.load(Ordering::SeqCst), 2);
}
