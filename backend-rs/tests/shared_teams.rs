use axum::{Router, body::Body, http::Request};
use http_body_util::BodyExt;
use personal_agent_backend::{
    auth,
    config::Config,
    db, routes,
    state::{AppState, build_state},
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

struct Test {
    state: AppState,
    app: Router,
    _dir: TempDir,
}

impl Test {
    async fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let mut cfg = Config::build(dir.path().to_path_buf()).unwrap();
        cfg.model_provider = "mock".into();
        cfg.openai_api_key = None;
        cfg.openai_key_pool.clear();
        cfg.gateway_only = true;
        cfg.bot_teams_enabled = true;
        cfg.bot_teams_user_ids.clear();
        cfg.user_storage_quota_bytes = 1024;
        let state = build_state(cfg).await.unwrap();
        sqlx::query("INSERT INTO users(id,name,created_at) VALUES ('owner','Alpha','t'),('member','Beta','t'),('reader','Gamma','t')")
            .execute(&state.db).await.unwrap();
        for (token, user) in [
            ("a", "owner"),
            ("a2", "owner"),
            ("b", "member"),
            ("c", "reader"),
        ] {
            db::devices::create(
                &state.db,
                token,
                user,
                "desktop",
                "macos",
                &auth::hash_token(token),
                &db::now_iso(),
            )
            .await
            .unwrap();
        }
        let app = routes::app(state.clone());
        Self {
            state,
            app,
            _dir: dir,
        }
    }

    async fn call(
        &self,
        token: &str,
        method: &str,
        path: &str,
        payload: Value,
        expected: u16,
    ) -> Value {
        let req = Request::builder()
            .method(method)
            .uri(if path.starts_with("/v1/") {
                path.into()
            } else {
                format!("/v1/shared-teams{path}")
            })
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap();
        let response = self.app.clone().oneshot(req).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            status.as_u16(),
            expected,
            "{method} {path} {token} {}",
            String::from_utf8_lossy(&bytes)
        );
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).to_string()))
    }

    async fn post(&self, token: &str, path: &str, payload: Value, expected: u16) -> Value {
        self.call(token, "POST", path, payload, expected).await
    }

    async fn get(&self, token: &str, path: &str, expected: u16) -> Value {
        self.call(token, "GET", path, Value::Null, expected).await
    }

    async fn room(&self) -> String {
        let input = json!({"client_team_id":"one","name":"公开群","members":[
            {"bot_id":"public-1","display_name":"一号","role":"核对材料","allow_files":true},
            {"bot_id":"public-2","display_name":"二号"}],
            "coordinator_id":"public-1","allow_files":true,"invite":{"username":"Beta","role":"executor"}});
        let result = self.post("a", "", input.clone(), 201).await;
        let room = format!("/{}", result["id"].as_str().unwrap());
        assert!(room.starts_with("/st-"));
        assert_eq!(result["revision"], 1);
        assert_eq!(self.post("a", "", input, 200).await["id"], result["id"]);
        room
    }

    async fn decision(&self, token: &str, room: &str, action: &str) -> Value {
        let list = self.get(token, "", 200).await;
        let team = list
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == &room[1..])
            .unwrap();
        json!({"action":action,"person_id":team["membership_id"],"role":team["my_role"]})
    }

    async fn join(&self, token: &str, room: &str) -> i64 {
        self.post(
            token,
            &format!("{room}/people"),
            self.decision(token, room, "accept").await,
            200,
        )
        .await["revision"]
            .as_i64()
            .unwrap()
    }

    async fn count(&self, query: &str) -> i64 {
        sqlx::query_scalar(query)
            .fetch_one(&self.state.db)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn shared_team_avatars_follow_active_membership_and_account_changes() {
    use base64::prelude::{BASE64_STANDARD, Engine};

    let t = Test::new().await;
    let room = t.room().await;
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, 128, 128);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[120; 128 * 128 * 3]).unwrap();
    writer.finish().unwrap();
    let png = format!("data:image/png;base64,{}", BASE64_STANDARD.encode(data));
    let save = |token, value: &str| {
        t.call(
            token,
            "PUT",
            "/v1/settings",
            json!({"values":{"user_avatar":value}}),
            200,
        )
    };
    let saved = save("a", &png).await;
    let id = saved["user_avatar"].as_str().unwrap();
    assert!(id.starts_with("photo:"));
    let photo = format!("/v1/avatars/{id}");
    save("b", "face:4").await;
    let invited = t.get("a", &room, 200).await;
    assert_eq!(invited["people"][1]["avatar"], Value::Null);
    t.get("b", &photo, 404).await;
    t.join("b", &room).await;
    let active = t.get("b", &room, 200).await;
    assert_eq!(active["people"][0]["avatar"], id);
    assert_eq!(active["people"][1]["avatar"], "face:4");
    t.get("b", &photo, 200).await;
    t.get("c", &photo, 404).await;
    t.post(
        "a",
        &format!("{room}/people"),
        json!({"action":"remove","person_id":active["membership_id"]}),
        200,
    )
    .await;
    t.get("b", &photo, 404).await;
    save("a2", "face:24").await;
    assert_eq!(t.get("a", "/v1/me", 200).await["user"]["avatar"], "face:24");
    assert_eq!(
        t.get("a", &room, 200).await["people"][0]["avatar"],
        "face:24"
    );
    t.get("a", &photo, 404).await;
}

#[tokio::test]
async fn shared_team_rejects_decisions_for_replaced_invitations_and_roles() {
    let t = Test::new().await;
    let room = t.room().await;
    let people = format!("{room}/people");
    let decision = t.decision("b", &room, "accept").await;
    t.post("b", &people, json!({"action":"accept"}), 409).await;
    t.post(
        "a",
        &people,
        json!({"action":"role","person_id":decision["person_id"],"role":"observer"}),
        200,
    )
    .await;
    t.post("b", &people, decision, 409).await;
    let decline = t.decision("b", &room, "decline").await;
    t.post(
        "a",
        &people,
        json!({"action":"remove","person_id":decline["person_id"]}),
        200,
    )
    .await;
    t.post(
        "a",
        &people,
        json!({"action":"invite","username":"Beta","role":"observer"}),
        200,
    )
    .await;
    t.post("b", &people, decline, 409).await;
    t.join("b", &room).await;
    let leave = t.decision("b", &room, "leave").await;
    t.post("b", &people, leave.clone(), 200).await;
    t.post(
        "a",
        &people,
        json!({"action":"invite","username":"Beta","role":"observer"}),
        200,
    )
    .await;
    t.join("b", &room).await;
    t.post("b", &people, leave, 409).await;
    t.get("b", &room, 200).await;
}

#[tokio::test]
async fn shared_teams_join_boundary_receipts_roles_and_rejoin() {
    let t = Test::new().await;
    let room = t.room().await;
    let people = format!("{room}/people");
    let messages = format!("{room}/messages");
    assert_eq!(t.get("b", "", 200).await[0]["my_status"], "invited");
    t.get("b", &room, 404).await;
    t.get("c", &room, 404).await;
    let old = t
        .post(
            "a",
            &messages,
            json!({"revision":1,"client_msg_id":"before","text":"旧资料",
        "attachments":[{"name":"历史.md","base64":"aGk="}]}),
            202,
        )
        .await;
    let before = t.get("a", &room, 200).await;
    let old_file = &before["messages"][0]["files"][0]["id"];
    let old_path = format!("{room}/files/{}", old_file.as_str().unwrap());
    t.get("b", &old_path, 404).await;
    assert_eq!(t.join("b", &room).await, 2);
    let joined = t.get("b", &room, 200).await;
    assert_eq!(joined["messages"], json!([]));
    t.get("b", &old_path, 404).await;
    let events = t.get("b", &format!("{room}/events?after=0"), 200).await;
    assert_eq!(events["events"].as_array().unwrap().len(), 1);
    assert!(
        !events
            .to_string()
            .contains(old["message_id"].as_str().unwrap())
    );
    t.post(
        "a",
        &messages,
        json!({"revision":2,"client_msg_id":"quote","text":"引用","quote_ids":[old["message_id"]]}),
        404,
    )
    .await;
    t.post(
        "a",
        &messages,
        json!({"revision":2,"client_msg_id":"reuse","text":"引用","file_ids":[old_file]}),
        404,
    )
    .await;
    let input = json!({"revision":2,"client_msg_id":"same","text":"普通 @public-1","person_mentions":["owner"]});
    let msg = t.post("b", &messages, input.clone(), 202).await;
    assert_eq!(msg["assignments"], json!([]));
    let other = t.post("a", &messages, input.clone(), 202).await;
    assert_ne!(other["message_id"], msg["message_id"]);
    let mut changed = input.clone();
    changed["text"] = json!("修改");
    t.post("b", &messages, changed, 409).await;
    for seq in [&other["seq"], &msg["seq"]] {
        assert_eq!(
            t.post("b", &format!("{room}/read"), json!({"seq":seq}), 200)
                .await["read_seq"],
            other["seq"]
        );
    }
    let page = t
        .get("a2", &format!("{room}?before_seq={}", other["seq"]), 200)
        .await;
    assert_eq!(page["messages"][1]["id"], msg["message_id"]);
    assert_eq!(page["messages"][1]["person_mentions"], json!(["owner"]));
    let member = &page["people"][1]["id"];
    t.post(
        "b",
        &people,
        json!({"action":"invite","username":"Gamma"}),
        403,
    )
    .await;
    t.post(
        "a",
        &people,
        json!({"action":"role","person_id":member,"role":"observer"}),
        200,
    )
    .await;
    assert_eq!(t.post("b", &messages, input.clone(), 200).await, msg);
    t.post(
        "b",
        &messages,
        json!({"revision":3,"client_msg_id":"new","text":"观察者"}),
        403,
    )
    .await;
    t.post(
        "a",
        &people,
        json!({"action":"remove","person_id":member}),
        200,
    )
    .await;
    t.get("b", &room, 404).await;
    t.get("b", &format!("{room}/events"), 404).await;
    t.post(
        "a",
        &people,
        json!({"action":"invite","username":"Beta","role":"executor"}),
        200,
    )
    .await;
    t.join("b", &room).await;
    let again = t.get("b", &room, 200).await;
    assert_eq!(again["messages"], json!([]));
    assert_ne!(again["membership_id"], joined["membership_id"]);
    t.get(
        "b",
        &format!("{room}/events?after={}", joined["cursor"]),
        409,
    )
    .await;
    t.post("b", &messages, input, 409).await;
    assert_eq!(t.count("SELECT COUNT(*) FROM shared_messages").await, 3);
    assert_eq!(
        t.count(
            "SELECT COUNT(*) FROM events WHERE type LIKE 'team.%' AND payload_json LIKE '%普通%'"
        )
        .await,
        0
    );
    assert_eq!(
        t.count(
            "SELECT COUNT(*) FROM events WHERE user_id='member' AND type='team.access_revoked'"
        )
        .await,
        1
    );
    assert_eq!(t.count("SELECT COUNT(*) FROM inference_requests").await, 0);
    assert_eq!(t.count("SELECT COUNT(*) FROM shared_assignments").await, 0);
    assert_eq!(t.count("SELECT COUNT(*) FROM bot_teams").await, 0);
    assert_eq!(t.count("SELECT COUNT(*) FROM team_messages").await, 0);
}

#[tokio::test]
async fn shared_teams_staged_files_and_atomic_post() {
    let t = Test::new().await;
    let room = t.room().await;
    let people = format!("{room}/people");
    let messages = format!("{room}/messages");
    let files = format!("{room}/files");
    t.post(
        "a",
        &people,
        json!({"action":"invite","username":"Gamma"}),
        200,
    )
    .await;
    t.join("b", &room).await;
    let revision = t.join("c", &room).await;
    let input = json!({"name":"材料.md","text":"draft"});
    t.post("c", &files, input.clone(), 403).await;
    t.post("b", &files, json!({"name":"../foo.md","text":"draft"}), 400)
        .await;
    let quota = |storage_bytes| {
        db::account_limits::set_quota(
            &t.state.db,
            "member",
            db::account_limits::UserQuota {
                concurrency: None,
                storage_bytes,
            },
        )
    };
    quota(Some(4)).await.unwrap();
    t.post("b", &files, input.clone(), 413).await;
    quota(Some(5)).await.unwrap();
    let file = t.post("b", &files, input, 201).await;
    quota(None).await.unwrap();
    let path = format!("{files}/{}", file["id"].as_str().unwrap());
    t.get("a", &path, 404).await;
    t.get("b", &path, 404).await;
    assert_eq!(t.get("a", &files, 200).await, json!([]));
    let send = json!({"revision":revision,"client_msg_id":"same","text":"群文件","file_ids":[file["id"]],
        "attachments":[{"name":"第二份.csv","base64":"YQ=="}]});
    t.post("a", &messages, send.clone(), 404).await;
    let mut invalid = send.clone();
    invalid["mentions"] = json!(["public-2"]);
    t.post("b", &messages, invalid, 403).await;
    assert_eq!(t.count("SELECT COUNT(*) FROM shared_files").await, 1);
    assert_eq!(t.count("SELECT COUNT(*) FROM shared_messages").await, 0);
    quota(Some(5)).await.unwrap();
    t.post("b", &messages, send.clone(), 413).await;
    assert_eq!(t.count("SELECT COUNT(*) FROM shared_messages").await, 0);
    quota(None).await.unwrap();
    let a = t.post("b", &messages, send.clone(), 202).await;
    assert_eq!(t.get("a", "", 200).await[0]["unread_count"], 1);
    assert_eq!(t.get("b", "", 200).await[0]["unread_count"], 0);
    assert_eq!(t.post("b", &messages, send, 200).await, a);
    assert_eq!(
        db::files::used_bytes(&t.state.db, "member").await.unwrap(),
        6
    );
    t.post(
        "b",
        &files,
        json!({"name":"large.md","text":"x".repeat(1020)}),
        413,
    )
    .await;
    let page = t.get("c", &room, 200).await;
    assert_eq!(page["messages"][0]["files"][0]["name"], "材料.md");
    assert_eq!(page["messages"][0]["files"][1]["name"], "第二份.csv");
    assert_eq!(t.get("c", &path, 200).await, "draft");
    t.call("a", "PATCH", &path, json!({"pinned":true}), 204)
        .await;
    assert_eq!(
        t.get("c", &format!("{files}?pinned=true"), 200).await[0]["id"],
        file["id"]
    );
    t.call("c", "DELETE", &path, json!({}), 403).await;
    t.call("b", "DELETE", &path, json!({}), 204).await;
    t.get("a", &path, 404).await;
    assert_eq!(
        db::files::used_bytes(&t.state.db, "member").await.unwrap(),
        1
    );
    t.post("b", &people, t.decision("b", &room, "leave").await, 200)
        .await;
    t.get("b", &files, 404).await;
}

impl Test {
    async fn assign(&self, room: &str, client: &str, token: &str, extra: Value) -> Value {
        let team = self.get(token, room, 200).await;
        let mut input = json!({"revision":team["team"]["revision"],"client_msg_id":client,"text":"请核对","mentions":["public-1"]});
        input
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let receipt = self
            .post(token, &format!("{room}/messages"), input, 202)
            .await;
        receipt["assignments"][0].clone()
    }

    async fn approve(&self, room: &str, assignment: &Value) {
        self.post(
            "a",
            &format!("{room}/approvals"),
            json!({"decision":"approve","message_id":assignment["message_id"]}),
            200,
        )
        .await;
    }

    async fn infer(
        &self,
        device: &str,
        aid: &str,
        lease: i64,
        request: &str,
        expected: u16,
        claim: &Value,
    ) -> String {
        let messages = personal_agent_backend::desktop::Gateway::group_messages(claim);
        let body = json!({"protocol":1,"request_id":request,"model_id":"mock/mock-1","purpose":"group",
            "assignment_id":aid,"lease_version":lease,"tools":[],"messages":messages});
        let reply = self
            .post(device, "/v1/inference/requests", body, expected)
            .await;
        if expected == 200 {
            assert_eq!(
                self.count("SELECT COUNT(*) FROM inference_requests WHERE status='completed'")
                    .await,
                1,
                "{reply}"
            );
            let output: String = reply
                .as_str()
                .unwrap()
                .lines()
                .filter_map(|line| line.strip_prefix("data:"))
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .filter(|event| event["type"] == "text_delta")
                .map(|event| event["text"].as_str().unwrap().to_owned())
                .collect();
            assert!(!output.is_empty());
            return output;
        }
        String::new()
    }
}

#[tokio::test]
async fn shared_teams_approved_device_claim_and_final_reply_once() {
    let t = Test::new().await;
    let room = t.room().await;
    t.join("b", &room).await;
    let quote = t
        .post(
            "b",
            &format!("{room}/messages"),
            json!({"revision":2,"client_msg_id":"q","text":"公开文字"}),
            202,
        )
        .await;
    let assignment=t.assign(&room,"post","b",json!({"text":"公开回复 @public-2","attachments":[{"name":"材料.txt","base64":"aGk="}],"quote_ids":[quote["message_id"]]})).await;
    let aid = assignment["id"].as_str().unwrap();
    let queue = format!("{room}/assignments");
    let task = format!("{queue}/{aid}");
    let claim = format!("{task}/claim");
    assert_eq!(assignment["approval"], "pending");
    assert_eq!(t.count("SELECT COUNT(*) FROM inference_requests").await, 0);
    assert_eq!(t.get("a", &queue, 200).await, json!([]));
    t.get("b", &queue, 403).await;
    t.post("a", &claim, json!({}), 409).await;
    t.post(
        "b",
        &format!("{room}/approvals"),
        json!({"decision":"approve","message_id":assignment["message_id"]}),
        403,
    )
    .await;
    let approval_path = format!("{room}/approvals");
    let approval_body = json!({"decision":"approve","message_id":assignment["message_id"]});
    let (approved, repeated) = tokio::join!(
        t.post("a", &approval_path, approval_body.clone(), 200),
        t.post("a2", &approval_path, approval_body, 200)
    );
    assert_eq!(approved, repeated);
    assert_eq!(approved["assignments"][0]["id"], aid);
    t.post(
        "a",
        &approval_path,
        json!({"decision":"reject","message_id":assignment["message_id"]}),
        409,
    )
    .await;
    assert_eq!(t.get("a2", &queue, 200).await, json!([]));
    assert_eq!(t.get("a", &queue, 200).await[0]["id"], aid);
    let (winner, _) = tokio::join!(
        t.post("a", &claim, json!({}), 200),
        t.post("a2", &claim, json!({}), 409)
    );
    assert_eq!(winner["lease_version"], 1);
    assert_eq!(
        winner["materials"],
        json!([{"name":"材料.txt","text":"hi"}])
    );
    assert_eq!(winner["message"]["quotes"][0]["excerpt"], "公开文字");
    assert_eq!(winner["assignment"]["status"], "running");
    t.post("a", &claim, json!({}), 409).await;
    t.post(
        "a",
        &format!("{task}/renew"),
        json!({"lease_version":1}),
        200,
    )
    .await;
    let complete = format!("{task}/complete");
    let body = json!({"lease_version":1,"request_id":"first","text":"仅最终回复 @public-2"});
    t.post("a", &complete, body.clone(), 409).await;
    t.infer("a2", aid, 1, "wrong", 403, &winner).await;
    let mut tampered = winner.clone();
    tampered["materials"][0]["text"] = json!("个人资料");
    t.infer("a", aid, 1, "first", 403, &tampered).await;
    assert_eq!(t.count("SELECT COUNT(*) FROM inference_requests").await, 0);
    let text = t.infer("a", aid, 1, "first", 200, &winner).await;
    assert!(text.contains("@public-2"));
    t.infer("a", aid, 1, "second", 409, &winner).await;
    t.post("a", &complete, body, 409).await;
    assert_eq!(
        t.count("SELECT COUNT(*) FROM shared_messages WHERE role='assistant'")
            .await,
        0
    );
    let body = json!({"lease_version":1,"request_id":"first","text":text});
    t.post("a2", &complete, body.clone(), 409).await;
    let (one, two) = tokio::join!(
        t.post("a", &complete, body.clone(), 200),
        t.post("a", &complete, body, 200)
    );
    assert_eq!(one, two);
    assert_eq!(one["provider"], "mock");
    assert_eq!(one["status"], "completed");
    t.post(
        "a",
        &complete,
        json!({"lease_version":1,"request_id":"first","text":"其他回复"}),
        409,
    )
    .await;
    assert_eq!(
        t.count("SELECT COUNT(*) FROM shared_messages WHERE role='assistant'")
            .await,
        1
    );
    assert_eq!(t.count("SELECT COUNT(*) FROM inference_requests").await, 1);
    assert_eq!(t.count("SELECT COUNT(*) FROM shared_assignments").await, 1);
    assert_eq!(t.count("SELECT COUNT(*) FROM team_assignments").await, 0);
    let page = t.get("b", &room, 200).await;
    assert_eq!(page["messages"][2]["id"], one["response_id"]);
    assert_eq!(page["messages"][2]["content"], text);
    assert_eq!(page["messages"][2]["mentions"], json!([]));
    assert_eq!(page["assignments"][0]["provider"], Value::Null);
    assert_eq!(page["assignments"][0]["input_tokens"], 0);
    assert_eq!(page["bindings"], json!({}));
}

#[tokio::test]
async fn shared_teams_lease_expiry_and_owner_serialization() {
    let t = Test::new().await;
    let room = t.room().await;
    let msg = t
        .assign(
            &room,
            "race",
            "a",
            json!({"mentions":["public-1","public-2"]}),
        )
        .await;
    let queue = format!("{room}/assignments");
    let tasks = t.get("a", &queue, 200).await;
    assert_eq!(tasks.as_array().unwrap().len(), 2);
    let aid = msg["id"].as_str().unwrap();
    let first = format!("{queue}/{aid}");
    let second = format!("{queue}/{}", tasks[1]["id"].as_str().unwrap());
    t.post("a", &format!("{first}/claim"), json!({}), 200).await;
    t.post("a", &format!("{second}/claim"), json!({}), 409)
        .await;
    sqlx::query("UPDATE shared_assignments SET lease_until=0 WHERE status='running'")
        .execute(&t.state.db)
        .await
        .unwrap();
    t.post(
        "a",
        &format!("{first}/renew"),
        json!({"lease_version":1}),
        409,
    )
    .await;
    let claim = t.post("a", &format!("{first}/claim"), json!({}), 200).await;
    assert_eq!(claim["lease_version"], 2);
    t.infer("a", aid, 1, "stale", 409, &claim).await;
    let text = t.infer("a", aid, 2, "new", 200, &claim).await;
    sqlx::query("UPDATE shared_assignments SET lease_until=0 WHERE status='running'")
        .execute(&t.state.db)
        .await
        .unwrap();
    t.post("a", &format!("{first}/claim"), json!({}), 409).await;
    t.post(
        "a",
        &format!("{first}/complete"),
        json!({"lease_version":2,"request_id":"new","text":text}),
        409,
    )
    .await;
    assert_eq!(t.count("SELECT COUNT(*) FROM shared_assignments WHERE status='interrupted' AND request_id='new'").await,1);
    let stopped = t
        .post("a", &format!("{second}/cancel"), json!({}), 200)
        .await;
    assert_eq!(stopped["status"], "blocked");
    assert_eq!(
        t.count("SELECT COUNT(*) FROM shared_messages WHERE role='assistant'")
            .await,
        0
    );
}

#[tokio::test]
async fn shared_teams_change_binding_then_revoke_device() {
    let t = Test::new().await;
    let room = t.room().await;
    let job = t.assign(&room, "device", "a", json!({})).await;
    let aid = job["id"].as_str().unwrap();
    let task = format!("{room}/assignments/{aid}");
    let claim = t.post("a", &format!("{task}/claim"), json!({}), 200).await;
    let binding = format!("{room}/bindings");
    t.post(
        "a",
        &binding,
        json!({"bot_id":"public-1","device_id":"b"}),
        403,
    )
    .await;
    t.post("a2", &binding, json!({"bot_id":"public-1"}), 200)
        .await;
    assert_eq!(t.get("a", &room, 200).await["bindings"]["public-1"], "a2");
    t.post(
        "a",
        &format!("{task}/renew"),
        json!({"lease_version":1}),
        409,
    )
    .await;
    t.infer("a", aid, 1, "late", 409, &claim).await;
    let new = t.assign(&room, "new", "a", json!({})).await;
    let next = format!("{room}/assignments/{}/claim", new["id"].as_str().unwrap());
    t.post("a", &next, json!({}), 409).await;
    t.post("a2", &next, json!({}), 200).await;
    sqlx::query("UPDATE devices SET revoked_at='t' WHERE id='a2'")
        .execute(&t.state.db)
        .await
        .unwrap();
    assert!(t.get("a", &room, 200).await["bindings"]["public-1"].is_null());
    t.get("a2", &room, 401).await;
    assert_eq!(
        t.count("SELECT COUNT(*) FROM shared_assignments WHERE status='interrupted'")
            .await,
        2
    );
    assert_eq!(t.count("SELECT COUNT(*) FROM inference_requests").await, 0);
}

#[tokio::test]
async fn shared_teams_withdraw_or_revoke_stops_pending_and_running() {
    let t = Test::new().await;
    let room = t.room().await;
    t.join("b", &room).await;
    let job = t
        .assign(
            &room,
            "withdraw",
            "b",
            json!({"attachments":[{"name":"input.txt","base64":"aGk="}]}),
        )
        .await;
    let path = format!("{room}/assignments/{}", job["id"].as_str().unwrap());
    t.approve(&room, &job).await;
    let claim = t.post("a", &format!("{path}/claim"), json!({}), 200).await;
    let file = claim["message"]["files"][0]["id"].as_str().unwrap();
    t.call(
        "b",
        "DELETE",
        &format!("{room}/files/{file}"),
        json!({}),
        204,
    )
    .await;
    t.infer("a", job["id"].as_str().unwrap(), 1, "withdraw", 409, &claim)
        .await;
    let running = t.assign(&room, "role", "b", json!({})).await;
    t.approve(&room, &running).await;
    let aid = running["id"].as_str().unwrap();
    let task = format!("{room}/assignments/{aid}");
    let active = t.post("a", &format!("{task}/claim"), json!({}), 200).await;
    let text = t.infer("a", aid, 1, "revoked", 200, &active).await;
    let pending = t.assign(&room, "pending", "b", json!({})).await;
    assert_eq!(pending["approval"], "pending");
    t.post(
        "b",
        &format!("{room}/people"),
        t.decision("b", &room, "leave").await,
        200,
    )
    .await;
    t.post(
        "a",
        &format!("{task}/complete"),
        json!({"lease_version":1,"request_id":"revoked","text":text}),
        409,
    )
    .await;
    assert_eq!(
        t.count("SELECT COUNT(*) FROM shared_assignments WHERE status='blocked'")
            .await,
        3
    );
    assert_eq!(
        t.count("SELECT COUNT(*) FROM shared_messages WHERE role='assistant'")
            .await,
        0
    );
}

#[derive(Default)]
struct Waiting(tokio::sync::Notify);

#[async_trait::async_trait]
impl personal_agent_backend::agent::providers::Provider for Waiting {
    async fn stream(
        &self,
        _: Vec<personal_agent_backend::agent::types::Message>,
        _: Vec<Value>,
        _: &str,
        _: tokio::sync::mpsc::Sender<personal_agent_backend::agent::types::ProviderEvent>,
    ) -> anyhow::Result<()> {
        self.0.notify_one();
        std::future::pending().await
    }
}

#[tokio::test]
async fn shared_teams_live_inference_stops_without_owner_polling() {
    for expire in [true, false] {
        let t = Test::new().await;
        let room = t.room().await;
        t.join("b", &room).await;
        let job = t.assign(&room, "inflight", "b", json!({})).await;
        t.approve(&room, &job).await;
        let aid = job["id"].as_str().unwrap();
        let task = format!("{room}/assignments/{aid}");
        let claim = t.post("a", &format!("{task}/claim"), json!({}), 200).await;
        let messages = personal_agent_backend::desktop::Gateway::group_messages(&claim);
        let model = std::sync::Arc::new(Waiting::default());
        t.state
            .runtime
            .providers
            .register("waiting", model.clone(), Some("test".into()));
        let request = json!({"protocol":1,"request_id":"inflight","model_id":"waiting/test","purpose":"group",
            "assignment_id":aid,"lease_version":1,"tools":[],"messages":messages});
        let revoke = async {
            model.0.notified().await;
            let sql = if expire {
                "UPDATE shared_assignments SET lease_until=0 WHERE status='running'"
            } else {
                "UPDATE users SET disabled_at='now' WHERE id='member'"
            };
            sqlx::query(sql).execute(&t.state.db).await.unwrap();
        };
        tokio::time::timeout(std::time::Duration::from_secs(8), async {
            tokio::join!(t.post("a", "/v1/inference/requests", request, 200), revoke);
        })
        .await
        .unwrap();
        assert_eq!(
            t.count("SELECT COUNT(*) FROM inference_requests WHERE status='cancelled'")
                .await,
            1
        );
        if !expire {
            assert_eq!(
                t.count("SELECT COUNT(*) FROM inference_requests WHERE cancel_requested=1")
                    .await,
                1
            );
            t.get("b", &room, 401).await;
        }
        t.post(
            "a",
            &format!("{task}/complete"),
            json!({"lease_version":1,"request_id":"inflight","text":"已中止"}),
            409,
        )
        .await;
        assert_eq!(
            t.count("SELECT COUNT(*) FROM shared_messages WHERE role='assistant'")
                .await,
            0
        );
    }
}

#[tokio::test]
async fn shared_teams_join_blocks_pending_material_and_approval() {
    let t = Test::new().await;
    let room = t.room().await;
    let job = t.assign(&room, "before", "a", json!({})).await;
    let task = format!("{room}/assignments/{}", job["id"].as_str().unwrap());
    t.post("a", &format!("{task}/claim"), json!({}), 200).await;
    t.join("b", &room).await;
    t.post(
        "a",
        &format!("{task}/renew"),
        json!({"lease_version":1}),
        409,
    )
    .await;
    assert_eq!(t.get("b", &room, 200).await["assignments"], json!([]));
    let ask = t.assign(&room, "reject", "b", json!({})).await;
    let rejected = t
        .post(
            "a",
            &format!("{room}/approvals"),
            json!({"message_id":ask["message_id"],"decision":"reject"}),
            200,
        )
        .await;
    assert_eq!(rejected["assignments"][0]["approval"], "rejected");
    assert_eq!(t.count("SELECT COUNT(*) FROM inference_requests").await, 0);
    assert_eq!(
        t.count("SELECT COUNT(*) FROM shared_assignments WHERE status='blocked'")
            .await,
        2
    );
}
