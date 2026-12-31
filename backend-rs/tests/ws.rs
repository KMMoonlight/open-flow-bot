use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio_tungstenite::tungstenite::Message;

use personal_agent_backend::config::Config;
use personal_agent_backend::events::record_event;
use personal_agent_backend::routes;
use personal_agent_backend::services::pairing::create_pairing_code;
use personal_agent_backend::state::build_state;

#[tokio::test]
async fn websocket_hello_and_turn_events() {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.conversation_queue_enabled = true;
    config.conversation_queue_user_ids.clear();
    config.conversation_queue_dispatch = false;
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
    client
        .post(format!("{base}/v1/conversations/{conversation_id}/queue"))
        .bearer_auth(&token)
        .json(&json!({"text":"private input", "client_msg_id":"ws-q"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let frame = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
                let event: Value = serde_json::from_str(&text).unwrap();
                if event["event"] == "queue.changed" {
                    break event;
                }
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(frame["conversation_id"], conversation_id);
    assert_eq!(frame["payload"], json!({"revision":1}));
    assert!(!frame.to_string().contains("private input"));
    let _ = socket.close(None).await;
    server.abort();
}

#[tokio::test]
async fn websocket_marks_truncated_replay_past_the_limit() {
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
    let user_id = pair["user_id"].as_str().unwrap().to_string();

    for index in 0..201 {
        record_event(
            &state.db,
            "test.filler",
            None,
            None,
            None,
            json!({"index": index}),
        )
        .await
        .unwrap();
    }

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
    assert_eq!(hello["replay_truncated"], true);

    let watermark = hello["server_seq"].as_i64().unwrap();
    let event = record_event(
        &state.db,
        "queue.changed",
        None,
        None,
        None,
        json!({"revision": 9}),
    )
    .await
    .unwrap();
    assert!(event.seq > watermark);
    let mut old = event.clone();
    old.seq = watermark;
    state.bus.publish_event(old);
    state.bus.publish_event(event.clone());

    let mut replayed = 0;
    let mut live = 0;
    loop {
        let next = tokio::time::timeout(Duration::from_secs(3), socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let Message::Text(text) = next else {
            panic!("expected a text frame")
        };
        let value: Value = serde_json::from_str(text.as_str()).unwrap();
        if value["type"] == "ping" {
            break;
        }
        assert_eq!(value["user_id"], user_id.as_str());
        if value["event"] == "queue.changed" {
            assert_eq!(value["seq"], event.seq);
            assert_eq!(replayed, 200);
            live += 1;
            socket
                .send(Message::Text(json!({"type":"ping"}).to_string().into()))
                .await
                .unwrap();
        } else {
            replayed += 1;
        }
    }
    let _ = socket.close(None).await;
    assert_eq!(replayed, 200);
    assert_eq!(live, 1);
    server.abort();
}
