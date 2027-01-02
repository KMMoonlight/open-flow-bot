use personal_agent_backend::db;
use sqlx::sqlite::SqlitePoolOptions;

#[tokio::test]
async fn default_bot_name_upgrade_preserves_custom_names() {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    let mut previous = sqlx::migrate!("./migrations");
    previous.migrations.to_mut().retain(|m| m.version < 95);
    previous.run(&pool).await.unwrap();
    sqlx::raw_sql(
        r#"
        INSERT INTO users(id,name,created_at) VALUES
            ('a','Alpha','1'),('b','Beta','1'),('c','Gamma','1'),('d','Delta','1'),('e','Echo','1');
        INSERT INTO bots(id,user_id,name,created_at,updated_at,archived_at) VALUES
            ('auto','a','Default','1','2',NULL),
            ('second','a','Default','2','2',NULL),
            ('renamed','b','我的助手','1','2',NULL),
            ('manual','c','Default','1','1',NULL),
            ('changed-back','d','Default','1','3',NULL),
            ('archived','e','Default','1','2','2'),
            ('replacement','e','Default','3','3',NULL);
        INSERT INTO audit_log(action,target,detail_json,created_at) VALUES
            ('bot.updated','auto','{"name":"Default"}','2'),
            ('bot.created','manual','{"name":"Default"}','1'),
            ('bot.updated','changed-back','{"name":"之前的名称"}','2'),
            ('bot.updated','changed-back','{"name":"Default"}','3');
        "#,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    for (id, name) in [
        ("default", "默认助手"),
        ("auto", "默认助手"),
        ("archived", "默认助手"),
        ("replacement", "默认助手"),
        ("renamed", "我的助手"),
        ("second", "Default"),
        ("manual", "Default"),
        ("changed-back", "Default"),
    ] {
        let bot = db::bots::get_bot(&pool, id).await.unwrap().unwrap();
        assert_eq!(bot.name, name, "{id}");
    }
    let renamed = db::bots::ensure_default_bot(&pool, "b").await.unwrap();
    assert_eq!(renamed, "renamed");
    db::bots::archive_bot(&pool, "replacement").await.unwrap();
    let new_id = db::bots::ensure_default_bot(&pool, "e").await.unwrap();
    let new_bot = db::bots::get_bot(&pool, &new_id).await.unwrap().unwrap();
    assert_eq!(new_bot.name, "默认助手");
    sqlx::query("UPDATE bots SET name='Default' WHERE id='default'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    let bot = db::bots::get_bot(&pool, "default").await.unwrap().unwrap();
    assert_eq!(bot.name, "Default");
}

#[tokio::test]
async fn ux06_to_18_preserve_a_previously_active_workspace() {
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    let mut before = sqlx::migrate!("./migrations");
    before.migrations.to_mut().retain(|m| m.version <= 65);
    before.run(&db).await.unwrap();
    sqlx::raw_sql(r#"
      INSERT INTO devices(id,user_id,name,platform,token_hash,push_token,push_provider,created_at)
        VALUES('phone','default','Phone','web','hash','https://notify.example.com/hook','webhook','t');
      INSERT INTO conversations(id,title,created_at,updated_at)
        VALUES('chat','My chat','t','t');
      INSERT INTO turns(id,conversation_id,status,created_at)
        VALUES('first','chat','completed','t');
      INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at)
        VALUES('ask','chat','first','user','original question'||char(10)||char(10)||'Attached files:'||char(10)||'- private path','t'),
              ('reply','chat','first','assistant','original reply','t');
      INSERT INTO notifications(id,user_id,type,title,body,data_json,created_at)
        VALUES('notice','default','turn.completed','Done','summary','{"turn_id":"first","conversation_id":"chat"}','t');
      INSERT INTO conversation_queues(conversation_id,revision,updated_at) VALUES('chat',12,'t');
      INSERT INTO queue_items(id,conversation_id,client_msg_id,request_hash,position,text,attachments,created_at)
        VALUES('queued','chat','client','digest',1,'follow assistant','[]','t');
      INSERT INTO webhooks(id,name,secret,prompt_template,enabled,created_at)
        VALUES('hook','Existing hook','test-hook','existing template',1,'t');
      INSERT INTO bot_teams(id,user_id,name,coordinator_id,created_at,updated_at)
        VALUES('team','default','My team','default','t','t');
      INSERT INTO team_boards VALUES('board','default','team','original','hash',2,'completed','{"title":"Original board"}','t');
      INSERT INTO browser_holds VALUES('first','default','https://example.org','held',1);
      INSERT INTO weekly_inbox VALUES('default','key','weekly','inbox','previous copy','receipt','t');
      INSERT INTO weekly_records VALUES('default','draft','weekly',
        '{"state":"uncertain","delivery_key":"confirmed-once","body":"previous draft"}','t'),
        ('default','draft','webdav-doc',
        '{"state":"uncertain","delivery_key":"confirmed-doc","body":"document draft","chat":{"conversation":"chat","seq":2,"turn":"first","bot":"default","title":"My chat"}}','t');
      INSERT INTO dev_sessions(id,user_id,turn_id,device_id,scope,kind,revision,status,stdout,created_at,expires_at)
        VALUES('old-cli','default','first','phone','default','cli','sha','exited','old receipt','t','t');
    "#).execute(&db).await.unwrap();
    for _ in 0..2 {
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
    }
    let unread = db::activity::unread(&db, "default", &[]).await.unwrap();
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0].turn.as_deref(), Some("first"));
    assert_eq!(unread[0].conversation.as_deref(), Some("chat"));
    let answer_seq: i64 = sqlx::query_scalar("SELECT seq FROM messages WHERE id='reply'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(unread[0].message_seq, Some(answer_seq));
    assert!(
        db::notifications::list(&db, "default", false, None, 5, 0)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        db::notifications::mark_all_read(&db, "default")
            .await
            .unwrap(),
        0
    );
    let counts = db::notifications::conversation_unread(&db, "default")
        .await
        .unwrap();
    assert_eq!(counts.len(), 1);
    assert_eq!(counts[0].conversation, "chat");
    assert_eq!(counts[0].count, 1);
    sqlx::query(
        "INSERT INTO signoff_requests(turn_id,reviewer_id,requested_at) VALUES('first','default','t')",
    )
    .execute(&db)
    .await
    .unwrap();
    assert!(
        db::notifications::conversation_unread(&db, "default")
            .await
            .unwrap()
            .is_empty()
    );
    let inbox = db::notifications::list(&db, "default", false, None, 5, 0)
        .await
        .unwrap();
    let data: serde_json::Value = serde_json::from_str(&inbox[0].data_json).unwrap();
    assert_eq!(data["message_seq"], answer_seq);
    assert_eq!(data["subject"]["title"], "My chat");
    assert_eq!(data["subject"]["request"], "original question");
    assert!(!inbox[0].data_json.contains("private path"));
    sqlx::query("DELETE FROM signoff_requests WHERE turn_id='first'")
        .execute(&db)
        .await
        .unwrap();
    let stored = db::notifications::get(&db, "default", "notice")
        .await
        .unwrap()
        .unwrap();
    assert!(!stored.data_json.contains("original question"));
    let boards = db::history::boards(&db, "default").await.unwrap();
    assert_eq!(boards[0].0["title"], "Original board");
    assert!(db::history::boards(&db, "other").await.unwrap().is_empty());
    let (phase, receipt): (String,String) = sqlx::query_as(
        "SELECT phase,receipt FROM browser_holds,weekly_inbox WHERE turn_id='first' AND draft_id='weekly'")
        .fetch_one(&db).await.unwrap();
    assert_eq!(phase, "released");
    assert_eq!(receipt, "receipt");
    assert!(
        db::history::reports(&db, "other").await.unwrap()["drafts"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let archive = db::history::reports(&db, "default").await.unwrap();
    assert_eq!(archive["drafts"].as_array().unwrap().len(), 2);
    assert!(
        archive["drafts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["delivery_key"] == "confirmed-once" && d["body"] == "previous draft")
    );
    let retired_tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('webhooks','webhook_deliveries','webhook_nonces','draft_transfers')",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(retired_tables, 0);
    let legacy_push: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pragma_table_info('devices') WHERE name IN ('push_token','push_provider')",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(legacy_push, 0);
    let kept: i64=sqlx::query_scalar(r#"
       SELECT (SELECT count(*) FROM messages WHERE content='original reply')
        + (SELECT count(*) FROM bot_teams WHERE chat_id IS NULL AND name='My team')
        + (SELECT count(*) FROM weekly_records WHERE id='webdav-doc' AND json_extract(body,'$.delivery_key')='confirmed-doc'
            AND json_extract(body,'$.state')='uncertain')
        + (SELECT count(*) FROM weekly_records WHERE id='weekly')
        + (SELECT count(*) FROM queue_items q JOIN conversation_queues c USING(conversation_id)
            WHERE q.position=1 AND q.text='follow assistant' AND q.model_choice IS NULL AND c.revision=12)
    "#).fetch_one(&db).await.unwrap();
    assert_eq!(kept, 5);
    let created: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM saved_results)+(SELECT count(*) FROM conversation_models)
         +(SELECT count(*) FROM project_exchanges)+(SELECT count(*) FROM project_sessions)
         +(SELECT count(*) FROM browser_places)",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(created, 0);
    let session: (String, Option<String>) = sqlx::query_as(
        "SELECT stdout,code FROM dev_sessions WHERE user_id='default' AND id='old-cli'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(session, ("old receipt".into(), None));
    let ephemeral:i64=sqlx::query_scalar("SELECT count(*) FROM sqlite_master WHERE name IN ('active_views','board_decisions','clear_active_device')").fetch_one(&db).await.unwrap();
    assert_eq!(ephemeral, 0);
    assert!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&db)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn ux08_attachment_order_survives_upgrade_copy_and_compaction() {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    let mut before = sqlx::migrate!("./migrations");
    before.migrations.to_mut().retain(|m| m.version <= 75);
    before.run(&pool).await.unwrap();
    sqlx::raw_sql(
        r#"
      INSERT INTO conversations(id,title,created_at,updated_at)
       VALUES('a','Original','t','t'),('b','Copy','t','t');
      INSERT INTO messages(seq,id,conversation_id,role,content,created_at)
       VALUES(21,'original','a','user','compare','t'),(22,'copy','b','user','compare','t');
      INSERT INTO files(id,sha256,name,mime,size,path,created_at)
       VALUES('z','h1','one','text/plain',7,'p1','t'),('a','h2','two','text/plain',7,'p2','t'),
             ('r','h3','three','text/plain',7,'p3','t'),('d','h4','four','text/plain',7,'p4','t');
      INSERT INTO message_attachments(message_seq,file_id) VALUES(21,'z'),(21,'a');
    "#,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    sqlx::query("PRAGMA reverse_unordered_selects=ON")
        .execute(&pool)
        .await
        .unwrap();
    for file in ["r", "a", "d"] {
        db::messages::attach_file(&pool, 21, file).await.unwrap();
    }
    {
        let mut tx = pool.begin().await.unwrap();
        db::messages::copy_attachments(&mut tx, 21, 22, "default")
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
    sqlx::query("VACUUM").execute(&pool).await.unwrap();
    for (seq, chat) in [(21, "a"), (22, "b")] {
        let rows = db::messages::attachments_for(&pool, &[seq]).await.unwrap();
        let expected = ["z", "a", "r", "d"];
        assert_eq!(
            rows.iter().map(|f| f.file_id.as_str()).collect::<Vec<_>>(),
            expected
        );
        let mut conn = pool.acquire().await.unwrap();
        let preview = db::branches::files(&mut conn, chat, seq, "default")
            .await
            .unwrap();
        assert_eq!(
            preview
                .iter()
                .map(|f| f.file_id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[tokio::test]
async fn idle_migration_keeps_one_job_per_legacy_schedule() {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    let mut before = sqlx::migrate!("./migrations");
    before.migrations.to_mut().retain(|m| m.version < 79);
    before.run(&pool).await.unwrap();
    sqlx::raw_sql("INSERT INTO conversation_heartbeats VALUES('c','default','default','check',120,0,'next','last','created','updated');
        INSERT INTO jobs(id,name,schedule,kind,timezone,prompt,created_at,updated_at) VALUES('normal','job','every 2h','interval','UTC','work','a','b');")
        .execute(&pool).await.unwrap();
    for _ in 0..2 {
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    }
    let job = db::jobs::find(&pool, "heartbeat:c").await.unwrap().unwrap();
    assert!(job.idle_only);
    assert_eq!(job.enabled, 0);
    assert_eq!(job.prompt, "check");
    assert_eq!(job.conversation_id.as_deref(), Some("c"));
    assert_eq!(job.schedule, "every 120s");
    assert_eq!(job.last_run_at.as_deref(), Some("last"));
    assert_eq!(job.next_run_at.as_deref(), Some("next"));
    assert!(
        !db::jobs::find(&pool, "normal")
            .await
            .unwrap()
            .unwrap()
            .idle_only
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM jobs")
            .fetch_one(&pool)
            .await
            .unwrap(),
        2
    );
    let row = db::heartbeats::get(&pool, "c").await.unwrap().unwrap();
    assert_eq!(row.interval_seconds, 120);
}

#[tokio::test]
async fn avatar_upgrade_preserves_the_previous_selection() {
    for version in [79, 80] {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        let mut previous = sqlx::migrate!("./migrations");
        previous
            .migrations
            .to_mut()
            .retain(|m| m.version <= version);
        previous.run(&pool).await.unwrap();
        db::settings::set(&pool, "default", "user_avatar", "face:3")
            .await
            .unwrap();
        for _ in 0..2 {
            sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        }
        let selection = db::settings::value(&pool, "default", "user_avatar")
            .await
            .unwrap();
        assert_eq!(selection.as_deref(), Some("face:3"));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM user_avatars")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }
}

#[tokio::test]
async fn team_files_upgrade_keeps_existing_access_and_private_attachments() {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    let mut previous = sqlx::migrate!("./migrations");
    previous.migrations.to_mut().retain(|m| m.version < 85);
    previous.run(&pool).await.unwrap();
    sqlx::raw_sql(r#"
        INSERT INTO users(id,name,role,created_at) VALUES('other','Beta','user','t');
        INSERT INTO bot_teams(id,user_id,name,coordinator_id,created_at,updated_at)
            VALUES('team','default','Team','default','t','t');
        INSERT INTO team_people(id,team_id,user_id,name,role,status,joined_at,created_at)
            VALUES('member','team','other','Beta','observer','active','t','t');
        INSERT INTO team_messages(id,team_id,role,author_id,display_name,content,files_json,created_at)
            VALUES('before','team','user','default','Alpha','legacy','[{"id":"private","name":"personal.txt","size":10}]','t');
    "#).execute(&pool).await.unwrap();
    for _ in 0..2 {
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    }
    let page = db::teams::page(&pool, "other", "team", i64::MAX, 50)
        .await
        .unwrap();
    assert!(page.team.shared);
    assert_eq!(page.messages.len(), 1);
    assert_eq!(page.messages[0].files[0].name, "personal.txt");
    assert!(
        db::teams::files::list(&pool, "other", "team", Default::default())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        db::teams::files::read(&pool, "other", "team", "private")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn user_quota_migration_preserves_users_and_removes_deleted_accounts_limits() {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    let mut previous = sqlx::migrate!("./migrations");
    previous.migrations.to_mut().retain(|m| m.version < 94);
    previous.run(&pool).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO users(id,name,created_at) VALUES('legacy','Legacy','t');
         INSERT INTO files(id,user_id,sha256,name,mime,size,path,created_at)
         VALUES('keep','default','digest','existing','text/plain',13,'existing','t');",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    let rows = db::users::list_with_usage(&pool).await.unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(row.quota.concurrency, None);
        assert_eq!(row.quota.storage_bytes, None);
        assert_eq!(
            row.files_bytes,
            if row.user.id == "default" { 13 } else { 0 }
        );
    }
    db::account_limits::set_quota(
        &pool,
        "legacy",
        db::account_limits::UserQuota {
            concurrency: Some(2),
            storage_bytes: Some(100),
        },
    )
    .await
    .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    assert_eq!(
        db::account_limits::storage_limit(&pool, "legacy", 50)
            .await
            .unwrap(),
        100
    );
    sqlx::query("DELETE FROM users WHERE id='legacy'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        db::account_limits::storage_limit(&pool, "legacy", 50)
            .await
            .unwrap(),
        50
    );
}

#[tokio::test]
async fn upgrade_from_retired_inbox_schema_keeps_surviving_documents() {
    use base64::{Engine, prelude::BASE64_STANDARD};
    use personal_agent_backend::config::Config;
    let temp = tempfile::tempdir().unwrap();
    let mut config = Config::build(temp.path().to_path_buf()).unwrap();
    config.database_url = format!("sqlite://{}/old.db?mode=rwc", temp.path().display());
    let pool = sqlx::SqlitePool::connect(&config.database_url)
        .await
        .unwrap();
    let mut previous = sqlx::migrate!("./migrations");
    previous.migrations.to_mut().retain(|m| m.version <= 102);
    previous.run(&pool).await.unwrap();
    sqlx::raw_sql(
        r#"DROP TABLE weekly_inbox;
        INSERT INTO weekly_records VALUES('default','draft','document','{"body":"kept"}','t');"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE _sqlx_migrations SET checksum=? WHERE version=102")
        .bind(
            BASE64_STANDARD
                .decode("maCLyI+fOGDrK2mw4hahjesiUOiPnDL/OeEsoMapB+MJdKUo0z1+xzrNRterJv34")
                .unwrap(),
        )
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    for _ in 0..2 {
        let db = db::connect(&config).await.unwrap();
        assert_eq!(
            db::history::reports(&db, "default").await.unwrap()["drafts"][0]["body"],
            "kept"
        );
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM weekly_inbox")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(count, 0);
        db.close().await;
    }
}
