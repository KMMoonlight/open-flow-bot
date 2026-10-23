use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio_tungstenite::tungstenite::Message;

use personal_agent_backend::config::Config;
use personal_agent_backend::routes;
use personal_agent_backend::services::pairing::create_pairing_code;
use personal_agent_backend::state::build_state;

#[tokio::test]
async fn websocket_hello_and_turn_events() {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    config.executor_url = "http://127.0.0.1:9".into();
    let state = build_state(config).await.unwrap();
    let code = create_pairing_code(&state.db, 10).await.unwrap();
    let app = routes::app(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();
    let pair: Value = client
        .post(format!("{base}/v1/pair"))
        .json(&json!({"code": code, "device_name": "ws", "platform": "macos"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let token = pair["token"].as_str().unwrap().to_string();

    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v1/stream"))
        .await
        .unwrap();
    socket
        .send(Message::Text(
            json!({"type": "hello", "token": token, "since_seq": 0})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    let hello = tokio::time::timeout(Duration::from_secs(3), socket.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let hello: Value = match hello {
        Message::Text(text) => serde_json::from_str(text.as_str()).unwrap(),
        other => panic!("unexpected frame: {other:?}"),
    };
    assert_eq!(hello["type"], "hello");
    assert_eq!(hello["replay_truncated"], false);
    socket
        .send(Message::Text(
            json!({"type": "ack", "seq": 0}).to_string().into(),
        ))
        .await
        .unwrap();
    let ack = tokio::time::timeout(Duration::from_secs(3), socket.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let ack: Value = match ack {
        Message::Text(text) => serde_json::from_str(text.as_str()).unwrap(),
        other => panic!("unexpected frame: {other:?}"),
    };
    assert_eq!(ack["type"], "ack");

    let conversation: Value = client
        .post(format!("{base}/v1/conversations"))
        .bearer_auth(&token)
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let conversation_id = conversation["id"].as_str().unwrap();
    let turn: Value = client
        .post(format!("{base}/v1/conversations/{conversation_id}/turns"))
        .bearer_auth(&token)
        .json(&json!({"text": "/echo ws-ok", "client_msg_id": "ws-1"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(turn["status"], "completed");

    let mut seen_completed = false;
    for _ in 0..40 {
        let frame = tokio::time::timeout(Duration::from_secs(3), socket.next()).await;
        let Ok(Some(Ok(Message::Text(text)))) = frame else {
            break;
        };
        let value: Value = serde_json::from_str(text.as_str()).unwrap();
        if value["type"] == "event" && value["event"] == "turn.completed" {
            seen_completed = true;
            break;
        }
    }
    assert!(seen_completed, "turn.completed event was not received");
    let _ = socket.close(None).await;
    server.abort();
}
