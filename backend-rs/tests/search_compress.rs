use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::post;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use axum::Json;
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

async fn conversation(state: &AppState, token: &str) -> String {
    let (_, value) = call(state, token, "POST", "/v1/conversations", Some(json!({}))).await;
    value["id"].as_str().unwrap().to_string()
}

async fn turn(state: &AppState, token: &str, conversation: &str, text: &str, id: &str) {
    let (status, _) = call(
        state,
        token,
        "POST",
        &format!("/v1/conversations/{conversation}/turns"),
        Some(json!({"text": text, "client_msg_id": id})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn search_finds_message_text() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    turn(&state, &token, &conversation, "/echo needle-alpha", "s1").await;
    let (status, hits) = call(&state, &token, "GET", "/v1/search?q=needle-alpha", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!hits["hits"].as_array().unwrap().is_empty());
    assert_eq!(hits["hits"][0]["conversation_id"], conversation);
    assert!(
        hits["hits"][0]["snippet"]
            .as_str()
            .unwrap()
            .contains("needle-alpha")
    );

    let (status, _) = call(&state, &token, "GET", "/v1/search?q=x", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn compression_creates_summary() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    for index in 0..6 {
        turn(
            &state,
            &token,
            &conversation,
            &format!("/echo message-{index}"),
            &format!("c{index}"),
        )
        .await;
    }
    let (status, result) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/conversations/{conversation}/compress"),
        Some(json!({"keep_tail": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["compressed"], true);
    assert!(
        result["summary"]["summary"]
            .as_str()
            .unwrap()
            .contains("user")
    );

    let (status, result) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/conversations/{conversation}/compress"),
        Some(json!({"keep_tail": 20})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["compressed"], false);
}

#[tokio::test]
async fn turn_attaches_uploaded_file() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    let boundary = "B";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"note.txt\"\r\nContent-Type: text/plain\r\n\r\nattachment-body\r\n--{boundary}--\r\n"
    );
    let app = routes::app(state.clone());
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/files")
                .header("authorization", format!("Bearer {token}"))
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
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let file: Value = serde_json::from_slice(&bytes).unwrap();
    let file_id = file["id"].as_str().unwrap();

    let (status, _) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/conversations/{conversation}/turns"),
        Some(json!({
            "text": "/echo got-file",
            "client_msg_id": "a1",
            "attachments": [file_id]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let (_, messages) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/conversations/{conversation}/messages"),
        None,
    )
    .await;
    let first = &messages["messages"][0];
    assert!(first["content"].as_str().unwrap().contains("note.txt"));
    assert_eq!(first["attachments"][0]["name"], "note.txt");
    let links: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM message_attachments")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(links, 1);
}

#[tokio::test]
async fn cjk_search_uses_trigram_index_and_like_fallback() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    turn(
        &state,
        &token,
        &conversation,
        "/echo 这是一个用于测试中文检索的句子",
        "cjk-1",
    )
    .await;

    let (status, hits) = call(
        &state,
        &token,
        "GET",
        "/v1/search?q=%E4%B8%AD%E6%96%87%E6%A3%80%E7%B4%A2",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        hits["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["conversation_id"] == conversation),
        "trigram search should find 中文检索: {hits}"
    );

    let (status, hits) = call(
        &state,
        &token,
        "GET",
        "/v1/search?q=%E4%B8%AD%E6%96%87",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        hits["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["conversation_id"] == conversation),
        "LIKE fallback should find 中文: {hits}"
    );
}

#[tokio::test]
async fn fts_search_is_order_independent() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    turn(&state, &token, &conversation, "/echo alpha beta", "fts-1").await;
    let (status, hits) = call(&state, &token, "GET", "/v1/search?q=beta%20alpha", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        hits["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["conversation_id"] == conversation),
        "FTS should match terms regardless of order: {hits}"
    );
}

#[tokio::test]
async fn search_modes_fall_back_and_report_the_actual_mode() {
    let (_dir, state, token) = setup().await;
    let conversation = conversation(&state, &token).await;
    turn(&state, &token, &conversation, "/echo needle-beta", "m1").await;

    let (status, body) = call(&state, &token, "GET", "/v1/search?q=needle-beta", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["mode"], "keyword");
    assert!(!body["hits"].as_array().unwrap().is_empty());

    let (status, body) = call(
        &state,
        &token,
        "GET",
        "/v1/search?q=needle-beta&mode=semantic",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["mode"], "keyword", "没有 embedding 时应回退并说明");
    assert!(!body["hits"].as_array().unwrap().is_empty());

    let (status, body) = call(
        &state,
        &token,
        "GET",
        "/v1/search?q=needle-beta&mode=hybrid",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["mode"], "keyword");
    assert!(!body["hits"].as_array().unwrap().is_empty());

    let (status, _) = call(
        &state,
        &token,
        "GET",
        "/v1/search?q=needle-beta&mode=fuzzy",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

async fn mock_embeddings() -> String {
    async fn handler(Json(body): Json<Value>) -> Json<Value> {
        let inputs: Vec<String> = body["input"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let data: Vec<Value> = inputs
            .iter()
            .enumerate()
            .map(|(index, text)| {
                let vector = if text.contains("alpha") {
                    vec![1.0, 0.0, 0.0]
                } else {
                    vec![0.0, 1.0, 0.0]
                };
                json!({"index": index, "embedding": vector})
            })
            .collect();
        Json(json!({"data": data, "model": "test-embedding"}))
    }
    let app = Router::new().route("/embeddings", post(handler));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn semantic_and_hybrid_modes_use_the_embedding_path() {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    config.executor_url = "http://127.0.0.1:9".into();
    config.openai_base_url = mock_embeddings().await;
    config.openai_api_key = Some("test-key".into());
    config.embedding_model = "test-embedding".into();
    let state = build_state(config.clone()).await.unwrap();
    let token = {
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
        value["token"].as_str().unwrap().to_string()
    };

    let conversation = conversation(&state, &token).await;
    turn(&state, &token, &conversation, "/echo alpha one", "e1").await;
    turn(&state, &token, &conversation, "/echo unrelated two", "e2").await;

    let rows: Vec<(i64, String)> = sqlx::query_as("SELECT seq, content FROM messages ORDER BY seq")
        .fetch_all(&state.db)
        .await
        .unwrap();
    for (seq, content) in &rows {
        let vector = if content.contains("alpha") {
            vec![1.0f32, 0.0, 0.0]
        } else {
            vec![0.0f32, 1.0, 0.0]
        };
        sqlx::query(
            "INSERT INTO message_embeddings(message_seq, user_id, bot_id, conversation_id, content_hash, embedding_json, model, created_at) VALUES(?, 'default', 'default', ?, ?, ?, ?, ?)",
        )
        .bind(seq)
        .bind(&conversation)
        .bind(format!("hash-{seq}"))
        .bind(serde_json::to_string(&vector).unwrap())
        .bind("test-embedding")
        .bind("2026-01-01T00:00:00Z")
        .execute(&state.db)
        .await
        .unwrap();
    }

    let (status, body) = call(
        &state,
        &token,
        "GET",
        "/v1/search?q=alpha&mode=semantic",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["mode"], "semantic", "有向量时应走语义路径: {body}");
    let hits = body["hits"].as_array().unwrap();
    assert!(!hits.is_empty(), "语义检索应有结果: {body}");
    assert!(
        hits[0]["snippet"].as_str().unwrap().contains("alpha"),
        "同向的那条应排第一: {body}"
    );

    let (status, body) = call(
        &state,
        &token,
        "GET",
        "/v1/search?q=alpha&mode=hybrid",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["mode"], "hybrid");
    let hits = body["hits"].as_array().unwrap();
    let mut seqs: Vec<i64> = hits.iter().filter_map(|hit| hit["seq"].as_i64()).collect();
    let unique = {
        let mut copy = seqs.clone();
        copy.sort_unstable();
        copy.dedup();
        copy.len()
    };
    assert_eq!(seqs.len(), unique, "hybrid 合并后不应有重复 seq: {body}");
    seqs.sort_unstable();
    assert!(!seqs.is_empty(), "hybrid 应有结果: {body}");
}
