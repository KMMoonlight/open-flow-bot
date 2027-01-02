use personal_agent_backend::{config::Config, db};
use serde_json::Value;
use sqlx::SqlitePool;
use std::{path::Path, process::Command};

async fn migrate_from_c1() -> (tempfile::TempDir, Config, SqlitePool) {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().canonicalize().unwrap().join("data");
    std::fs::create_dir_all(data.join("db")).unwrap();
    let mut cfg = Config::build(data.clone()).unwrap();
    cfg.capabilities.clear();
    cfg.database_url = format!("sqlite://{}/db/agent.db?mode=rwc", data.display());
    let db = SqlitePool::connect(&cfg.database_url).await.unwrap();
    let mut schema = sqlx::migrate!("./migrations");
    schema.migrations.to_mut().retain(|m| m.version <= 53);
    schema.run(&db).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO users(id,name,created_at) VALUES ('member','Beta','t'),('observer','Gamma','t');
        INSERT INTO users(id,name,created_at,disabled_at) VALUES('before','Disabled','t','x');
        INSERT INTO devices(id,user_id,name,platform,token_hash,created_at)
            VALUES ('main-device','default','main','web','main-token','t'),
                   ('other-device','member','other','web','other-token','t');
        INSERT INTO conversations(id,title,created_at,updated_at) VALUES('private','Private','t','t');
        INSERT INTO conversation_queues(conversation_id,revision,updated_at) VALUES('private',7,'t');
        INSERT INTO queue_items(id,conversation_id,client_msg_id,request_hash,position,text,attachments,created_at)
            VALUES('item','private','submitted','hash',1,'waiting input','[]','t');
        INSERT INTO memories(id,user_id,bot_id,content,source,created_at,updated_at)
            VALUES('old-memory','default','default','PRIVATE-MEMORY','manual','t','t');
        INSERT INTO bot_teams(id,user_id,name,coordinator_id,created_at,updated_at)
            VALUES('bot-team','default','old team','default','t','t');
        INSERT INTO team_members(team_id,bot_id,display_name,enabled,allow_files,joined_at)
            VALUES('bot-team','default','original',1,0,'t');
        INSERT INTO team_messages(id,team_id,role,content,created_at)
            VALUES('msg','bot-team','user','PRIVATE-TEAM-POST','t');"
    ).execute(&db).await.unwrap();
    db.close().await;
    let pool = db::connect(&cfg).await.unwrap();
    (tmp, cfg, pool)
}
async fn count(db: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(db).await.unwrap()
}
fn export(tmp: &Path, user: &str) -> Value {
    let target = tmp.join("out");
    let output = Command::new(env!("CARGO_BIN_EXE_admin"))
        .env_clear()
        .current_dir(tmp)
        .env("DATA_DIR", tmp.join("data"))
        .args(["user", "export", user])
        .arg(&target)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&std::fs::read(target.join(format!("user-{user}.json"))).unwrap())
        .unwrap()
}
#[tokio::test]
async fn populated_c1_database_keeps_private_scopes_and_persists_after_restart() {
    let (tmp, cfg, pool) = migrate_from_c1().await;
    assert!(db::teams::has_history(&pool, "default").await.unwrap());
    assert!(
        db::history::project_contributions(&pool, "default")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(count(&pool,"SELECT count(*) FROM memories WHERE id='old-memory' AND revision=1 AND confirmed_at IS NULL AND pending=0").await,1);
    assert_eq!(count(&pool, "SELECT count(*) FROM memory_grants").await, 0);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM execution_sync WHERE user_id='before' AND suspend=1"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM queue_items WHERE text='waiting input' AND position=1"
        )
        .await,
        1
    );
    let original = export(tmp.path(), "default");
    assert_eq!(
        original["bot_teams"][0]["messages"][0]["content"],
        "PRIVATE-TEAM-POST"
    );
    assert_eq!(original["pending_inputs"][0]["text"], "waiting input");
    assert_eq!(original["project_contributions"], serde_json::json!([]));
    pool.close().await;
    let reopened = db::connect(&cfg).await.unwrap();
    assert_eq!(
        count(&reopened, "SELECT count(*) FROM pragma_foreign_key_check").await,
        0
    );
    assert_eq!(
        count(
            &reopened,
            "SELECT count(*) FROM conversation_queues WHERE revision=7"
        )
        .await,
        1
    );
}
#[tokio::test]
async fn revocation_export_and_membership_deletion_keep_authorship() {
    let (tmp, _, pool) = migrate_from_c1().await;
    sqlx::raw_sql("INSERT INTO projects(id,owner,title,bot_id,updated_at) VALUES ('project','default','shared','default','t');
        INSERT INTO project_members(id,project,user_id,name,role,status) VALUES
          ('A','project','default','Alpha','owner','active'),('B','project','member','Beta','executor','active'),
          ('C','project','observer','Gamma','observer','invited');
        INSERT INTO project_items(id,project,member,actor,device,name,kind,state,title,text,created_at,updated_at) VALUES
          ('msg-a','project','A','default','main-device','Alpha','message','published','','Alpha shared','t','t'),
          ('msg-b','project','B','member','other-device','Beta','message','published','','Beta shared','t','t'),
          ('request','project','B','member','other-device','Beta','instruction','queued','','Beta queued','t','t');")
        .execute(&pool).await.unwrap();
    let out = export(tmp.path(), "member");
    let contributions = out["project_contributions"].as_array().unwrap();
    assert_eq!(contributions.len(), 2);
    assert_eq!(contributions[0]["text"], "Beta shared");
    for s in [
        "Alpha shared",
        "PRIVATE-MEMORY",
        "PRIVATE-TEAM-POST",
        "main-token",
        "other-token",
        "main-device",
    ] {
        assert!(!out.to_string().contains(s));
    }
    assert!(
        db::history::project_contributions(&pool, "observer")
            .await
            .unwrap()
            .is_empty()
    );
    sqlx::query("DELETE FROM users WHERE id='member'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(count(&pool,"SELECT count(*) FROM project_items WHERE id='request' AND name='Beta' AND state='cancelled'").await,1);
    assert_eq!(count(&pool,"SELECT count(*) FROM project_members WHERE id='B' AND status='removed' AND user_id IS NULL").await,1);
    assert_eq!(count(&pool,"SELECT count(*) FROM project_items WHERE id='msg-b' AND name='Beta' AND text='Beta shared'").await,1);
    sqlx::query("DELETE FROM users WHERE id='default'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        count(&pool, "SELECT count(*) FROM project_members").await,
        0
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM project_items").await, 0);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM pragma_foreign_key_check").await,
        0
    );
}

#[tokio::test]
async fn account_export_links_versions_without_console_or_device_secrets() {
    let (tmp, _, pool) = migrate_from_c1().await;
    sqlx::raw_sql(
        r#"INSERT INTO memory_controls VALUES('default',0,2);
           UPDATE memories SET revision=2,confirmed_at='approved' WHERE id='old-memory';
           INSERT INTO memory_grants VALUES('old-memory','default','bot-team');
           INSERT INTO memory_changes VALUES('old-memory',2,'manual','private','private-device-marker','approved');
           INSERT INTO memories(id,user_id,bot_id,content,source,created_at,updated_at)
             VALUES('a','default','default','Second rule','manual','t','t');
           INSERT INTO skill_installations VALUES('skill','default','default',2,1,1,'t');
           INSERT INTO skill_releases VALUES('skill',1,
             '{"title":"CSV","tools":["read_file"],"digest":"v1","example":"private-example-marker"}','t','private-run-marker');
           INSERT INTO skill_runs VALUES('use','skill',1,'turn','CSV','v1','t');
           INSERT INTO turns(id,conversation_id,status,created_at) VALUES('turn','private','completed','t');
           INSERT INTO dev_sessions(id,user_id,turn_id,device_id,scope,kind,revision,status,stdout,stderr,exit_code,created_at,expires_at)
             VALUES('session','default','turn','main-device','private-path-marker',
             'terminal','v1','done','private-out-marker','private-err-marker',0,'t','e');
           INSERT INTO dev_worktrees VALUES('tree','default','turn','private','private-workspace-marker','topic','c1','t');
           INSERT INTO browser_logins VALUES('default','private','https://private-login-marker.invalid','later');
           INSERT INTO web_subscriptions(device_id,user_id,fingerprint,revision,timezone)
             VALUES('main-device','default','private-sub-marker','r1','Asia/Shanghai');
           INSERT INTO model_charges VALUES('one','default','d',2,1),('two','default','d',3,0),('other','member','d',7,1);"#,
    ).execute(&pool).await.unwrap();
    let entries = db::library::list(&mut *pool.acquire().await.unwrap(), "default")
        .await
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].versions[0].manifest.title, "CSV");
    assert!(entries[0].versions[0].manifest.content.is_empty());
    assert_eq!(entries[0].history[0].digest, "v1");
    let out = export(tmp.path(), "default");
    let info = &out["account_activity"];
    let rows = out["memories"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|m| m.as_array().unwrap().len() == 5));
    let pos = rows.iter().position(|m| m[1] == "PRIVATE-MEMORY").unwrap();
    let old = &info["memory_metadata"][pos];
    assert_eq!(old["id"], "old-memory");
    assert_eq!(old["confirmed_at"], "approved");
    assert_eq!(old["grants"][0]["team_id"], "bot-team");
    assert_eq!(old["changes"][0]["revision"], 2);
    assert_eq!(info["memory_controls"][0]["inject"], false);
    assert_eq!(info["skill_versions"][0]["tools"][0], "read_file");
    assert_eq!(info["skill_versions"][0]["pinned"], 1);
    assert_eq!(info["skill_runs"][0]["digest"], "v1");
    assert_eq!(info["dev_sessions"][0]["exit_code"], 0);
    assert_eq!(info["worktrees"][0]["branch"], "topic");
    assert_eq!(info["web_subscriptions"][0]["timezone"], "Asia/Shanghai");
    assert_eq!(info["browser_logins"][0]["expires_at"], "later");
    assert_eq!(
        info["model_usage"][0],
        serde_json::json!({"day":"d","settled_micros":2,"reserved_micros":3})
    );
    assert!(!out.to_string().contains("-marker"));
    let member = export(tmp.path(), "member");
    assert_eq!(
        member["account_activity"]["model_usage"][0]["settled_micros"],
        7
    );
    for (key, rows) in member["account_activity"].as_object().unwrap() {
        if key != "model_usage" {
            assert_eq!(rows, &serde_json::json!([]), "{key}");
        }
    }
    sqlx::query("DELETE FROM memories WHERE id='old-memory'")
        .execute(&pool)
        .await
        .unwrap();
    let clean = export(tmp.path(), "default");
    assert!(!clean.to_string().contains("PRIVATE-MEMORY"));
    assert!(!clean["account_activity"].to_string().contains("old-memory"));
}

#[tokio::test]
async fn upgrading_approval_scope_keeps_claimed_and_uncertain_delivery_keys() {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    let mut previous = sqlx::migrate!("./migrations");
    previous.migrations.to_mut().retain(|m| m.version <= 62);
    previous.run(&pool).await.unwrap();
    sqlx::query("INSERT INTO devices(id,user_id,name,platform,token_hash,created_at) VALUES('device','default','Phone','web','old','t')")
        .execute(&pool).await.unwrap();
    let states = ["draft", "confirmed", "sending", "uncertain", "sent"];
    for state in states {
        let body = serde_json::json!({"state":state,"revision":4,"target":"team","body":"fixture",
            "chat":{"conversation":"chat","seq":1,"turn":"turn","bot":"default","title":"doc"},
            "delivery_key":"original","approved_version":3,"confirmed_by":"device","confirmed_at":"time"});
        sqlx::query("INSERT INTO weekly_records VALUES('default','draft',?,?,'t')")
            .bind(state)
            .bind(body.to_string())
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    db::devices::rotate_token(&pool, "device", "default", "rotated", "time")
        .await
        .unwrap();
    for state in states {
        let row: sqlx::types::Json<Value> =
            sqlx::query_scalar("SELECT body FROM weekly_records WHERE id=?")
                .bind(state)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(row["body"], "fixture");
        assert_eq!(row["target"], "team");
        if state == "confirmed" {
            assert_eq!(row["state"], "draft");
            assert_eq!(row["revision"], 5);
            assert!(row["delivery_key"].is_null() && row["approved_version"].is_null());
        } else {
            assert_eq!(row["state"], state);
            assert_eq!(row["revision"], 4);
            assert_eq!(row["delivery_key"], "original");
        }
    }
}
