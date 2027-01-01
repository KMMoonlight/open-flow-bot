use personal_agent_backend::{
    agent::types::ProviderEvent, config::Config, db, desktop::Gateway, routes, state::build_gateway,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

#[tokio::test]
async fn isolated_gateway_roundtrip() {
    let temp = tempfile::tempdir().unwrap();
    let mut config = Config::build(temp.path().into()).unwrap();
    config.model_provider = "mock".into();
    let state = build_gateway(config).await.unwrap();
    let token = Uuid::new_v4().to_string();
    db::devices::create(
        &state.db,
        "d",
        "default",
        "Desk",
        "macos",
        &personal_agent_backend::auth::hash_token(&token),
        &db::now_iso(),
    )
    .await
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let app = routes::app(state.clone());
    let service = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    let ready = client
        .get(format!("{server}/v1/ready"))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(ready["status"], "ready");
    assert!(ready["executor"].is_null());
    assert_eq!(ready["gateway_only"], true);
    for folder in ["workspace", "skills", "memory", "snapshots"] {
        assert!(!temp.path().join(folder).exists(), "{folder}");
    }
    let spec: Value = client
        .get(format!("{server}/openapi.json"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(spec["paths"]["/v1/inference/requests"].is_object());
    assert!(spec["paths"]["/v1/jobs"].is_null());
    assert!(spec["paths"]["/v1/chat/completions"].is_null());
    assert!(spec["components"]["schemas"]["JobResponse"].is_null());
    assert!(spec["paths"]["/v1/model-choices"]["post"].is_null());
    for endpoint in [
        "models",
        "model-choices",
        "inference/models",
        "me",
        "users/default/resources",
        "config",
    ] {
        let result = client
            .get(format!("{server}/v1/{endpoint}"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(result.status(), 200, "{endpoint}");
        if endpoint == "models" {
            let models: Value = result.json().await.unwrap();
            assert_eq!(models["object"], "list");
            for id in ["mock", "wency"] {
                assert!(
                    models["data"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|item| item["id"] == id)
                );
            }
        } else if endpoint == "config" {
            let fields = result.text().await.unwrap();
            assert!(fields.contains("API_RATE_LIMIT"));
            assert!(!fields.contains("BACKUP_KEEP"));
        }
    }
    let invalid = client
        .put(format!("{server}/v1/config"))
        .bearer_auth(&token)
        .json(&json!({"values":{"SCHEDULER_ENABLED":true}}))
        .send()
        .await
        .unwrap();
    assert_eq!(invalid.status(), 400);
    for uri in [
        "embeddings",
        "conversations",
        "jobs",
        "chat/completions",
        "workspace/start",
        "files",
        "mcp/call",
        "webhooks",
        "hooks/test",
        "browser/environments",
        "backups",
        "snapshots",
        "workspace",
    ] {
        let r = client
            .post(format!("{server}/v1/{uri}"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 404, "{uri}");
    }
    let gateway = Gateway::connect(server, token).await.unwrap();
    assert_eq!(gateway.identity["mode"], "gateway");
    assert_eq!(gateway.preferred(), Some(("mock", "mock-1")));
    for (text, tool) in [("/echo 沙箱验证", false), ("/shell echo 42", true)] {
        let tools = if tool {
            json!([{"type":"function","function":{"name":"shell","parameters":{"type":"object"}}}])
        } else {
            json!([])
        };
        let body = json!({"protocol":1,"request_id":Uuid::new_v4().to_string(),"messages":[{"role":"user","content":text}],"tools":tools,"model_id":"mock/mock-1"});
        let (tx, mut rx) = mpsc::channel(32);
        gateway.infer(body, tx).await.unwrap();
        let mut answer = String::new();
        let mut called = false;
        let mut done = false;
        while let Some(event) = rx.recv().await {
            match event {
                ProviderEvent::ToolCalls(calls) => {
                    assert_eq!(calls[0].arguments["command"], "echo 42");
                    called = true
                }
                ProviderEvent::Text(delta) => answer.push_str(&delta),
                ProviderEvent::Done => done = true,
                _ => {}
            }
        }
        assert!(done);
        assert_eq!(called, tool);
        if !tool {
            assert_eq!(answer, "沙箱验证");
        }
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM turns")
            .fetch_one(&state.db)
            .await
            .unwrap(),
        0
    );
    service.abort();
}

#[tokio::test]
async fn gateway_rejects_private_reads_and_writes() {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    let tmp = tempfile::tempdir().unwrap();
    let config = Config::build(tmp.path().into()).unwrap();
    let state = build_gateway(config).await.unwrap();
    db::devices::create(
        &state.db,
        "one",
        "default",
        "Desk",
        "macos",
        &personal_agent_backend::auth::hash_token("one"),
        &db::now_iso(),
    )
    .await
    .unwrap();
    let app = routes::app(state);
    for method in ["POST", "GET"] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/conversations")
                    .method(method)
                    .header("authorization", "Bearer one")
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
    }
}
