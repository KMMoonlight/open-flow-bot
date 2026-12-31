use std::{fs, path::Path, process::Command};

use personal_agent_backend::config::Config;
use personal_agent_backend::db::{self, status::TurnStatus};
use personal_agent_backend::services::conversation_queue::{self as queue, Change, Input};
use personal_agent_backend::services::instructions::{self, NewInstruction};
use personal_agent_backend::state::build_state;
use sqlx::SqlitePool;

fn admin(root: &Path, args: &[&str]) {
    let output = Command::new(env!("CARGO_BIN_EXE_admin"))
        .env_clear()
        .current_dir(root)
        .env("DATA_DIR", root.join("data"))
        .env("SNAPSHOTS_DIR", root.join("data/snapshots"))
        .env("ADMIN_RESTORE_CONFIRM", "1")
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

async fn old_database(url: &str, file: &Path) {
    let old = SqlitePool::connect(url).await.unwrap();
    let mut previous = sqlx::migrate!("./migrations");
    previous
        .migrations
        .to_mut()
        .retain(|migration| migration.version <= 45);
    previous.run(&old).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO conversations (id,title,created_at,updated_at) VALUES ('old','earlier','t','t');
         INSERT INTO turns (id,conversation_id,status,client_msg_id,created_at) VALUES
            ('done','old','completed','original','t'),('waiting','old','waiting_approval','ask','t');
         INSERT INTO messages (id,conversation_id,turn_id,role,content,created_at) VALUES
            ('m1','old','done','user','original','t'),('m2','old','waiting','user','question','t');
         INSERT INTO approvals (id,turn_id,tool_call_id,tool_name,action_json,status,expires_at,created_at)
            VALUES ('a','waiting','tool','ask_user','{}','pending','2099-01-01T00:00:00.000Z','t');
         INSERT INTO message_attachments (message_seq,file_id) SELECT seq, 'f' FROM messages WHERE id='m1';"
    ).execute(&old).await.unwrap();
    sqlx::query(
        "INSERT INTO files(id,sha256,name,mime,size,path,created_at)
        VALUES('f','test','file.txt','text/plain',5,?,'t')",
    )
    .bind(file.to_str().unwrap())
    .execute(&old)
    .await
    .unwrap();
    old.close().await;
}

async fn check_legacy(db: &SqlitePool) {
    let old = db::turns::get(db, "done").await.unwrap().unwrap();
    assert_eq!(old.status, TurnStatus::Completed);
    assert_eq!(old.client_msg_id.as_deref(), Some("original"));
    assert!(old.request_hash.is_none());
    let active = db::turns::get(db, "waiting").await.unwrap().unwrap();
    assert_eq!(active.status, TurnStatus::WaitingApproval);
    let (text, file, approval): (String, String, String) = sqlx::query_as(
        "SELECT m.content, f.path, a.status FROM messages m
         JOIN message_attachments ma ON ma.message_seq = m.seq
         JOIN files f ON f.id = ma.file_id JOIN approvals a ON a.id = 'a' WHERE m.id = 'm1'",
    )
    .fetch_one(db)
    .await
    .unwrap();
    assert_eq!(text, "original");
    assert_eq!(fs::read_to_string(file).unwrap(), "hello");
    assert_eq!(approval, "pending");
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(db)
        .await
        .unwrap();
    assert_eq!(integrity, "ok");
    assert!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(db)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn recovery_confirmation_expires_and_interrupted_claims_stay_consumed() {
    use db::recovery;
    let temp = tempfile::tempdir().unwrap();
    let mut config = Config::build(temp.path().to_owned()).unwrap();
    config.database_url = format!("sqlite://{}/test.db?mode=rwc", temp.path().display());
    let state = build_state(config.clone()).await.unwrap();
    let mut conn = state.db.acquire().await.unwrap();
    let user = "default";
    let mut receipt = recovery::RecoveryReceipt {
        id: "expired".into(),
        target_id: "target".into(),
        backup_id: "safety".into(),
        version: "v".into(),
        changes: 1,
        status: "prepared".into(),
        created_at: "2000-01-01T00:00:00.000Z".into(),
        expires_at: "2000-01-01T00:10:00.000Z".into(),
        finished_at: None,
    };
    recovery::insert(&mut conn, user, &receipt).await.unwrap();
    assert!(!recovery::claim(&mut conn, user, "expired").await.unwrap());
    receipt.id = "current".into();
    receipt.expires_at = "2999-01-01T00:00:00.000Z".into();
    recovery::insert(&mut conn, user, &receipt).await.unwrap();
    assert!(
        !recovery::claim(&mut conn, "other", "current")
            .await
            .unwrap()
    );
    assert!(recovery::claim(&mut conn, user, "current").await.unwrap());
    assert!(!recovery::available(&mut conn, user).await.unwrap());
    drop(conn);
    state.db.close().await;
    let next = build_state(config).await.unwrap();
    let mut conn = next.db.acquire().await.unwrap();
    assert!(recovery::available(&mut conn, user).await.unwrap());
    assert!(!recovery::claim(&mut conn, user, "current").await.unwrap());
    let saved = recovery::get(&mut conn, user, "target", "current")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.status, "interrupted");
    assert_eq!(saved.backup_id, "safety");
    assert!(saved.finished_at.is_some());
}

#[tokio::test]
async fn old_database_export_backup_and_isolated_restore_keep_pending_inputs_separate() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
    let mut config = Config::build(data.clone()).unwrap();
    config.database_url = format!("sqlite://{}/db/agent.db?mode=rwc", data.display());
    config.conversation_queue_enabled = true;
    config.conversation_queue_dispatch = false;
    config.conversation_queue_user_ids.clear();
    config.turn_instructions_enabled = true;
    config.turn_instructions_user_ids.clear();
    let file = data.join("files/file.txt");
    fs::create_dir_all(data.join("files")).unwrap();
    fs::write(&file, "hello").unwrap();
    fs::create_dir_all(data.join("snapshots")).unwrap();
    fs::write(data.join("snapshots/marker"), "old snapshot").unwrap();
    old_database(&config.database_url, &file).await;

    let state = build_state(config.clone()).await.unwrap();
    check_legacy(&state.db).await;
    let old = db::conversations::find(&state.db, "old", "default")
        .await
        .unwrap()
        .unwrap();
    assert!(old.pinned_at.is_none());
    let pinned = db::conversations::update(&state.db, "old", "default", None, None, Some(true))
        .await
        .unwrap()
        .unwrap();
    assert!(pinned.pinned_at.is_some());
    assert_eq!(pinned.title, "earlier");
    assert_eq!(pinned.updated_at, old.updated_at);
    assert!(!db::teams::has_history(&state.db, "default").await.unwrap());
    sqlx::raw_sql("INSERT INTO conversations(id,title,created_at,updated_at) VALUES('fork','fork','t','t');
        INSERT INTO conversation_forks(conversation_id,source_id,user_id,request_id,version,message_seq,message_count,draft,attachments_json,created_at)
          VALUES('fork','old','default','client','internal',1,0,'still a draft','[]','t');
        INSERT INTO workspace_recoveries(id,user_id,target_id,backup_id,version,changes,status,created_at,expires_at)
          VALUES('rec','default','target','backup','internal',2,'restored','t','u');
        INSERT INTO bot_teams(id,user_id,name,coordinator_id,created_at,updated_at)
          VALUES('team','default','group','default','t','t');
        INSERT INTO team_members(team_id,bot_id,display_name,enabled,allow_files,joined_at)
          VALUES('team','default','Developer',1,0,'t');
        INSERT INTO team_messages(id,team_id,role,content,created_at)
          VALUES('question','team','user','only in group','t');
        INSERT INTO team_sessions(id,team_id,bot_id,message_id,created_at)
          VALUES('session','team','default','question','t');
        INSERT INTO team_assignments(id,user_id,team_id,session_id,display_name,status,created_at)
          VALUES('assignment','default','team','session','Developer','blocked','t');")
        .execute(&state.db).await.unwrap();
    sqlx::raw_sql("INSERT INTO conversations(id,title,created_at,updated_at) VALUES('paused-c','pause','t','t');
        INSERT INTO turns(id,conversation_id,status,origin,created_at,pending_calls_json)
          VALUES('paused-t','paused-c','paused','interactive','t','{\"next_step_v1\":{},\"after_seq\":3}');
        INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at)
          VALUES('m3','paused-c','paused-t','user','new task','t');
        INSERT INTO side_questions(id,turn_id,user_id,client_msg_id,question,answer,through_seq,through_at,
          provider,model,status,input_tokens,output_tokens,cost_usd,created_at)
          VALUES('q','paused-t','default','once','question outside chat','only here',3,'t','mock','test','completed',10,6,0.01,'t');
        INSERT INTO turn_reviews(turn_id,scope,started_at,finished_at,verification,decision,decided_at)
          VALUES('done','private-scope','t','t','passed','accepted','t');
        INSERT INTO review_checks(id,turn_id,command,command_key,started_at,ended_at,exit_code,version,summary,status)
          VALUES('check','done','cargo test','internal-key','t','t',0,'tree','ok','passed');")
        .execute(&state.db).await.unwrap();
    let receipt = instructions::submit(
        &state,
        "default",
        "done",
        NewInstruction {
            client_msg_id: "late".into(),
            text: "late instruction".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(receipt.status, "not_applied");
    for name in ["withdrawn", "later"] {
        queue::mutate(
            &state,
            "default",
            "old",
            Change::Add(Input {
                timezone: None,
                require_review: false,
                model_choice: None,
                client_msg_id: name.into(),
                text: name.into(),
                attachments: vec!["f".into()],
            }),
        )
        .await
        .unwrap();
    }
    let list = queue::get(&state, "default", "old").await.unwrap();
    assert_eq!(list.predecessor_id.as_deref(), Some("waiting"));
    let current = queue::mutate(
        &state,
        "default",
        "old",
        Change::Withdraw {
            id: list.items[0].id.clone(),
            revision: list.revision,
        },
    )
    .await
    .unwrap();
    state.db.close().await;
    admin(&root, &["user", "export", "default", "export"]);
    let export: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("export/user-default.json")).unwrap()).unwrap();
    assert_eq!(export["messages"].as_array().unwrap().len(), 3);
    assert!(!export["messages"].to_string().contains("only here"));
    assert!(!export["messages"].to_string().contains("only in group"));
    assert_eq!(
        export["bot_teams"][0]["messages"][0]["content"],
        "only in group"
    );
    assert_eq!(
        export["bot_teams"][0]["assignments"][0]["session_id"],
        "session"
    );
    assert_eq!(export["conversation_forks"][0]["draft"], "still a draft");
    assert_eq!(export["workspace_recoveries"][0]["backup_id"], "backup");
    assert!(export["workspace_recoveries"][0].get("version").is_none());
    assert_eq!(export["side_questions"][0]["answer"], "only here");
    assert_eq!(export["side_questions"][0]["input_tokens"], 10);
    let review = &export["task_reviews"][0];
    assert_eq!(review["decision"], "accepted");
    assert_eq!(review["checks"][0]["exit_code"], 0);
    assert!(!review.to_string().contains("internal-key"));
    assert!(!review.to_string().contains("private-scope"));
    let instructions = export["turn_instructions"].as_array().unwrap();
    assert_eq!(instructions.len(), 1);
    assert_eq!(instructions[0]["id"], receipt.id);
    assert_eq!(instructions[0]["text"], "late instruction");
    assert!(instructions[0].get("request_hash").is_none());
    let pending = export["pending_inputs"].as_array().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["text"], "later");
    assert_eq!(pending[0]["attachments"][0], "f");
    assert!(pending[0].get("request_hash").is_none());
    admin(&root, &["backup", "backups"]);
    let copy = fs::read_dir(root.join("backups"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(copy.join("agent.db").is_file());
    fs::rename(&data, root.join("preserved")).unwrap();
    admin(&root, &["restore", copy.to_str().unwrap()]);
    let target = data.join("db/agent.db");
    let original = fs::read(copy.join("agent.db")).unwrap();
    assert_eq!(fs::read(&target).unwrap(), original);
    fs::write(&target, b"invalid SQLite fixture").unwrap();
    admin(&root, &["restore", copy.to_str().unwrap()]);
    assert_eq!(fs::read(&target).unwrap(), original);
    config.conversation_queue_enabled = false;
    config.turn_instructions_enabled = false;
    let restored = build_state(config).await.unwrap();
    check_legacy(&restored.db).await;
    let recovered = db::conversations::find(&restored.db, "old", "default")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(recovered.pinned_at, pinned.pinned_at);
    let team = db::teams::page(&restored.db, "default", "team", i64::MAX, 50)
        .await
        .unwrap();
    assert_eq!(team.assignments[0].status, "blocked");
    assert_eq!(team.messages[0].content, "only in group");
    assert_eq!(
        db::branches::draft(&restored.db, "default", "fork")
            .await
            .unwrap()
            .unwrap()
            .text
            .as_deref(),
        Some("still a draft")
    );
    assert_eq!(
        db::recovery::history(&restored.db, "default", 10)
            .await
            .unwrap()[0]
            .backup_id,
        "backup"
    );
    let parked = db::turns::get(&restored.db, "paused-t")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(parked.status, TurnStatus::Paused);
    assert!(
        db::turns::checkpoint_current(&restored.db, &parked, 3)
            .await
            .unwrap()
    );
    assert_eq!(
        db::side::for_export(&restored.db, "default").await.unwrap()[0]
            .answer
            .as_deref(),
        Some("only here")
    );
    assert_eq!(
        &db::reviews::for_export(&restored.db, "default")
            .await
            .unwrap()[0],
        review
    );
    let receipts = db::instructions::for_turn(&restored.db, "default", "done")
        .await
        .unwrap();
    assert_eq!(receipts[0].id, receipt.id);
    assert_eq!(receipts[0].status, "not_applied");
    assert_eq!(receipts[0].text, "late instruction");
    assert_eq!(
        fs::read_to_string(data.join("snapshots/marker")).unwrap(),
        "old snapshot"
    );
    let saved = queue::get(&restored, "default", "old").await.unwrap();
    assert!(!saved.enabled);
    assert_eq!(saved.revision, current.revision);
    assert_eq!(saved.items.len(), 1);
    assert_eq!(saved.items[0].id, current.items[0].id);
    assert_eq!(
        saved.items[0].attachments[0].name.as_deref(),
        Some("file.txt")
    );
    let cleared = queue::mutate(&restored, "default", "old", Change::Clear(saved.revision))
        .await
        .unwrap();
    assert!(cleared.items.is_empty());
    check_legacy(&restored.db).await;
    let mut tx = restored.db.begin().await.unwrap();
    assert!(
        db::conversations::delete_cascade(&mut tx, "paused-c", "default")
            .await
            .unwrap()
    );
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM side_questions")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(left, 0);
    sqlx::query("DELETE FROM turns WHERE user_id='default'")
        .execute(&mut *tx)
        .await
        .unwrap();
    let evidence: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM turn_reviews)+(SELECT COUNT(*) FROM review_checks)",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(evidence, 0);
    sqlx::query("DELETE FROM bot_teams WHERE user_id='default'")
        .execute(&mut *tx)
        .await
        .unwrap();
    let groups:i64=sqlx::query_scalar("SELECT (SELECT count(*) FROM team_assignments)+
        (SELECT count(*) FROM team_sessions)+(SELECT count(*) FROM team_messages)+(SELECT count(*) FROM team_members)")
        .fetch_one(&mut *tx).await.unwrap();
    assert_eq!(groups, 0);
    assert!(
        db::conversations::delete_cascade(&mut tx, "old", "default")
            .await
            .unwrap()
    );
    let fork: (Option<String>, String) = sqlx::query_as(
        "SELECT source_id,draft FROM conversation_forks WHERE conversation_id='fork'",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(fork, (None, "still a draft".into()));
    tx.rollback().await.unwrap();
}
