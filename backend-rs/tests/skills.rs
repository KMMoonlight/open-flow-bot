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
async fn skill_crud() {
    let (_dir, state, token) = setup().await;
    let (status, created) = call(
        &state,
        &token,
        "POST",
        "/v1/skills",
        Some(json!({
            "name": "weekly-report",
            "description": "Build the weekly report",
            "content": "1. Pull data\n2. Summarize\n3. Post"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["name"], "weekly-report");

    let (status, listing) = call(&state, &token, "GET", "/v1/skills", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listing[0]["description"], "Build the weekly report");

    let (status, skill) = call(&state, &token, "GET", "/v1/skills/weekly-report", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(skill["content"].as_str().unwrap().contains("Pull data"));

    let (status, _) = call(&state, &token, "DELETE", "/v1/skills/weekly-report", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&state, &token, "GET", "/v1/skills/weekly-report", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn personal_skill_validates_before_writing_and_keeps_the_original() {
    let (_dir, state, token) = setup().await;
    for input in [
        json!({"name":"bad--name","description":"valid","content":"step"}),
        json!({"name":"brief","description":"  ","content":"step"}),
        json!({"name":"brief","description":"valid","content":" \n "}),
        json!({"name":"brief","description":"valid","content":"text\0more"}),
        json!({"name":"brief","description":"字".repeat(1025),"content":"step"}),
        json!({"name":"brief","description":"valid","content":"字".repeat(100001)}),
        json!({"name":"brief","content":"---\nname: other\ndescription: valid\n---\nstep"}),
        json!({"name":"brief","content":"---\nname: brief\ndescription: [bad\n---\nstep"}),
        json!({"name":"brief","content":"---\nname: brief\n---\nstep"}),
    ] {
        let (status, _) = call(&state, &token, "POST", "/v1/skills", Some(input)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let (_, list) = call(&state, &token, "GET", "/v1/skills?personal=true", None).await;
    assert_eq!(list, json!([]));
    let body = json!({
        "name": "brief",
        "create_only": true,
        "content": "\u{feff}---\r\nname: brief\r\ndescription: >\r\n  整理决定\r\n  和负责人\r\nmetadata:\r\n  version: '1'\r\npinned: true\r\n---\r\n# 纪要\r\n---\r\n列出行动项"
    });
    let (status, skill) = call(&state, &token, "POST", "/v1/skills", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{skill}");
    assert_eq!(skill["description"], "整理决定 和负责人");
    assert_eq!(skill["content"], "# 纪要\r\n---\r\n列出行动项");
    assert_eq!(skill["pinned"], true);
    let mut change = json!({"name":"brief","description":"会议: 负责人 #1","content":"核对日期","create_only":true});
    let (status, _) = call(&state, &token, "POST", "/v1/skills", Some(change.clone())).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, original) = call(&state, &token, "GET", "/v1/skills/brief", None).await;
    assert_eq!(original, skill);
    change["create_only"] = json!(false);
    let (status, updated) = call(&state, &token, "POST", "/v1/skills", Some(change)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(updated["pinned"], true);
    assert_eq!(updated["description"], "会议: 负责人 #1");
    let raw = std::fs::read_to_string(updated["path"].as_str().unwrap()).unwrap();
    let head = raw.split("---").nth(1).unwrap();
    let meta: serde_yaml_ng::Value = serde_yaml_ng::from_str(head).unwrap();
    assert_eq!(meta["metadata"]["version"], "1");
    assert_eq!(meta["description"], "会议: 负责人 #1");
}

#[tokio::test]
async fn invalid_skill_name_is_rejected() {
    let (_dir, state, token) = setup().await;
    let (status, _) = call(
        &state,
        &token,
        "POST",
        "/v1/skills",
        Some(json!({"name": "../escape", "content": "x"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn curator_reports_and_archives_only_unused_skills() {
    let (_dir, state, token) = setup().await;
    for (name, pinned) in [
        ("unused", false),
        ("protected", true),
        ("referenced", false),
    ] {
        let (status, _) = call(
            &state,
            &token,
            "POST",
            "/v1/skills",
            Some(json!({
                "name": name,
                "description": name,
                "content": "steps",
                "pinned": pinned
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let (_, skill) = call(&state, &token, "GET", &format!("/v1/skills/{name}"), None).await;
        let path = skill["path"].as_str().unwrap().to_string();
        let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(
            std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400),
        )
        .unwrap();
    }
    let (status, _) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "uses-skill",
            "schedule": "in 1h",
            "prompt": "/echo run",
            "skills": ["referenced"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _) = call(
        &state,
        &token,
        "POST",
        "/v1/skills",
        Some(json!({
            "name": "used",
            "description": "loaded by a job",
            "content": "steps"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, skill) = call(&state, &token, "GET", "/v1/skills/used", None).await;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(skill["path"].as_str().unwrap())
        .unwrap();
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400))
        .unwrap();
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "uses-used",
            "schedule": "in 1h",
            "prompt": "/echo run",
            "skills": ["used"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let job_id = job["id"].as_str().unwrap();
    let (status, _) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/jobs/{job_id}/run"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &state,
        &token,
        "DELETE",
        &format!("/v1/jobs/{job_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, report) = call(&state, &token, "GET", "/v1/skills/curator", None).await;
    assert_eq!(status, StatusCode::OK);
    let skills = report["skills"].as_array().unwrap();
    let unused = skills.iter().find(|s| s["name"] == "unused").unwrap();
    assert_eq!(unused["stale"], true);
    assert_eq!(unused["suggested_action"], "archive");
    let protected = skills.iter().find(|s| s["name"] == "protected").unwrap();
    assert_eq!(protected["pinned"], true);
    assert_eq!(protected["suggested_action"], "keep");
    let referenced = skills.iter().find(|s| s["name"] == "referenced").unwrap();
    assert_eq!(referenced["referenced_by_jobs"], 1);
    assert_eq!(referenced["suggested_action"], "keep");
    let used = skills.iter().find(|s| s["name"] == "used").unwrap();
    assert_eq!(used["use_count"], 1, "{used}");
    assert!(used["last_used_at"].is_string(), "{used}");
    assert_eq!(used["age_days"], 0, "{used}");
    assert_eq!(used["stale"], false, "{used}");
    assert_eq!(used["suggested_action"], "keep", "{used}");

    for (name, expected) in [
        ("protected", StatusCode::CONFLICT),
        ("referenced", StatusCode::CONFLICT),
        ("unused", StatusCode::NO_CONTENT),
    ] {
        let (status, _) = call(
            &state,
            &token,
            "POST",
            &format!("/v1/skills/{name}/archive"),
            None,
        )
        .await;
        assert_eq!(status, expected, "{name}");
    }
    let (_, listing) = call(&state, &token, "GET", "/v1/skills", None).await;
    assert!(
        !listing
            .as_array()
            .unwrap()
            .iter()
            .any(|skill| skill["name"] == "unused")
    );
}

#[tokio::test]
async fn job_attaches_skill_context() {
    let (_dir, state, token) = setup().await;
    call(
        &state,
        &token,
        "POST",
        "/v1/skills",
        Some(json!({
            "name": "briefing",
            "description": "Daily briefing format",
            "content": "Always include three bullet points."
        })),
    )
    .await;
    let (status, job) = call(
        &state,
        &token,
        "POST",
        "/v1/jobs",
        Some(json!({
            "name": "brief",
            "schedule": "in 1h",
            "prompt": "/echo run",
            "skills": ["briefing"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let job_id = job["id"].as_str().unwrap();
    let (status, _) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/jobs/{job_id}/run"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, conversations) = call(&state, &token, "GET", "/v1/conversations", None).await;
    let conversation = conversations
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["title"].as_str().unwrap_or("").starts_with("brief"))
        .unwrap();
    let (_, messages) = call(
        &state,
        &token,
        "GET",
        &format!(
            "/v1/conversations/{}/messages",
            conversation["id"].as_str().unwrap()
        ),
        None,
    )
    .await;
    assert!(
        messages["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Always include three bullet points.")
    );
}
