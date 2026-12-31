use axum::{
    Json, Router,
    http::header::CONTENT_TYPE,
    routing::{get, post},
};
use personal_agent_backend::{
    agent::{
        Provider,
        anthropic::AnthropicProvider,
        gemini::GeminiProvider,
        openai::OpenAIProvider,
        responses::OpenAIResponsesProvider,
        types::{Message, ProviderEvent, ToolCall},
    },
    config::Config,
    db,
    desktop::Gateway,
    routes,
    state::build_state,
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;

async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    url
}

fn sse(values: Vec<Value>) -> String {
    values
        .into_iter()
        .map(|v| format!("data: {v}\n\n"))
        .collect()
}

fn tools() -> Value {
    json!([{"type":"function","function":{"name":"shell","parameters":{"type":"object"}}}])
}

fn request() -> Value {
    json!({"protocol":1,"request_id":"guard","model_id":"custom/test","messages":[{"role":"user","content":"test"}],"tools":tools()})
}

async fn adapter(api: &str, events: Vec<Value>, success: bool) {
    let body = sse(events);
    let url = serve(Router::new().fallback(post(move || async move {
        ([(CONTENT_TYPE, "text/event-stream")], body)
    })))
    .await;
    let timeout = Duration::from_secs(5);
    let provider: Box<dyn Provider> = match api {
        "openai" => Box::new(OpenAIProvider::new("key".into(), url, timeout, true)),
        "responses" => Box::new(OpenAIResponsesProvider::new("key".into(), url, timeout)),
        "anthropic" => Box::new(AnthropicProvider::new("key".into(), url, timeout, 1024)),
        "gemini" => Box::new(GeminiProvider::with_keys(vec!["key".into()], url, timeout)),
        _ => unreachable!(),
    };
    let (tx, mut rx) = mpsc::channel(32);
    let result = provider
        .stream(
            vec![Message::user("test")],
            tools().as_array().unwrap().clone(),
            "test",
            tx,
        )
        .await;
    assert_eq!(result.is_ok(), success, "{api} {result:?}");
    let mut calls = 0;
    let mut done = 0;
    while let Some(event) = rx.recv().await {
        match event {
            ProviderEvent::ToolCalls(items) => {
                calls += items.len();
                assert_eq!(items[0].arguments, json!({"command":"echo 23"}));
            }
            ProviderEvent::Done => done += 1,
            _ => (),
        }
    }
    assert_eq!((calls, done), (success as usize, success as usize), "{api}");
}

#[tokio::test]
async fn tools_require_a_complete_stream_and_valid_object() {
    let first = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"shell","arguments":"{\"command\":"}}]}}]});
    let rest = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"echo 23\"}"}}]}}]});
    let finish = json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]});
    adapter(
        "openai",
        vec![first.clone(), rest.clone(), finish.clone()],
        true,
    )
    .await;
    adapter("openai", vec![first.clone(), rest.clone()], false).await;
    adapter("openai", vec![first.clone(), finish.clone()], false).await;
    adapter(
        "openai",
        vec![
            first,
            rest,
            json!({"choices":[{"delta":{},"finish_reason":"length"}]}),
        ],
        false,
    )
    .await;
    adapter("openai",vec![json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"shell","arguments":"{}"}},{"index":1,"id":"c","function":{"name":"shell","arguments":"{}"}}]}}]}),finish],false).await;
    adapter("responses",vec![json!({"type":"response.output_item.done","item":{"id":"c","call_id":"c","name":"shell","type":"function_call","arguments":"{}"}})],false).await;
    adapter("anthropic",vec![json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"c","name":"shell","input":{}}})],false).await;
    adapter("gemini",vec![json!({"candidates":[{"content":{"parts":[{"functionCall":{"name":"shell","args":{}}}]}}]})],false).await;
}

fn mismatch() -> ToolCall {
    ToolCall {
        id: "call".into(),
        name: "shell".into(),
        arguments: json!({"command":"a"}),
        raw_arguments: "{\"command\":\"b\"}".into(),
    }
}

struct Inconsistent;
#[async_trait::async_trait]
impl Provider for Inconsistent {
    async fn stream(
        &self,
        _: Vec<Message>,
        _: Vec<Value>,
        _: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        tx.send(ProviderEvent::ToolCalls(vec![mismatch()])).await?;
        tx.send(ProviderEvent::Done).await?;
        Ok(())
    }
}

#[tokio::test]
async fn gateway_rejects_inconsistent_arguments_before_forwarding() {
    let tmp = tempfile::tempdir().unwrap();
    let mut config = Config::build(tmp.path().into()).unwrap();
    config.gateway_only = true;
    let s = build_state(config).await.unwrap();
    db::devices::create(
        &s.db,
        "d",
        "default",
        "Desk",
        "macos",
        &personal_agent_backend::auth::hash_token("token"),
        &db::now_iso(),
    )
    .await
    .unwrap();
    s.runtime
        .providers
        .register("custom", Arc::new(Inconsistent), Some("test".into()));
    let base = serve(routes::app(s)).await;
    let events = reqwest::Client::new()
        .post(format!("{base}/v1/inference/requests"))
        .bearer_auth("token")
        .json(&request())
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(events.contains("\"type\":\"error\""), "{events}");
    assert!(!events.contains("\"type\":\"tool_calls\""));
}

#[tokio::test]
async fn desktop_rejects_bad_arguments_duplicate_calls_and_missing_done() {
    let mut good = mismatch();
    good.raw_arguments = good.arguments.to_string();
    let mut broken = good.clone();
    broken.raw_arguments = "{".into();
    for (calls, complete) in [
        (vec![broken], true),
        (vec![mismatch()], true),
        (vec![good.clone(), good.clone()], true),
        (vec![good], false),
    ] {
        let mut events = vec![
            json!({"request_id":"guard","seq":1,"type":"accepted","model_id":"custom/test"}),
            json!({"request_id":"guard","seq":2,"type":"tool_calls","calls":calls}),
        ];
        if complete {
            events.push(json!({"request_id":"guard","seq":3,"type":"done"}));
        }
        let response = sse(events);
        let url = serve(
            Router::new()
                .route(
                    "/v1/capabilities",
                    get(|| async {
                        Json(json!({"protocol":1,"inference":1,"user_id":"abc","device_id":"d"}))
                    }),
                )
                .route(
                    "/v1/inference/models",
                    get(|| async { Json(json!({"protocol":1,"options":[]})) }),
                )
                .route(
                    "/v1/inference/requests",
                    post(move || async move { ([(CONTENT_TYPE, "text/event-stream")], response) }),
                ),
        )
        .await;
        let gateway = Gateway::connect(url, "token".into()).await.unwrap();
        let (tx, mut rx) = mpsc::channel(8);
        assert!(gateway.infer(request(), tx).await.is_err());
        assert!(rx.recv().await.is_none());
    }
}
