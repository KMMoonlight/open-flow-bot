use personal_agent_backend::{
    config::Config,
    db::{self, status::TurnStatus},
    error::ApiError,
    services::instructions::{self, NewInstruction},
    state::{AppState, build_state},
};
use tempfile::TempDir;

async fn setup(dir: &TempDir) -> AppState {
    let mut cfg = Config::build(dir.path().into()).unwrap();
    cfg.model_provider = "mock".into();
    cfg.turn_instructions_enabled = true;
    cfg.turn_instructions_user_ids = vec!["default".into()];
    let state = build_state(cfg).await.unwrap();
    db::conversations::create(
        &state.db,
        "c",
        "default",
        "default",
        "receipt",
        &db::now_iso(),
    )
    .await
    .unwrap();
    insert_turn(&state, "t").await;
    state
}
async fn insert_turn(state: &AppState, id: &str) {
    sqlx::query(
        "INSERT INTO turns(id,conversation_id,status,origin,created_at)
                 VALUES(?,'c','running','interactive','now')",
    )
    .bind(id)
    .execute(&state.db)
    .await
    .unwrap();
}
fn input(id: &str, text: &str) -> NewInstruction {
    NewInstruction {
        client_msg_id: id.into(),
        text: text.into(),
    }
}

#[tokio::test]
async fn simultaneous_retries_are_scoped_and_ordered_without_changing_history() {
    let temp = TempDir::new().unwrap();
    let state = setup(&temp).await;
    let send = || instructions::submit(&state, "default", "t", input("original", "只列三点"));
    let (a, b, c) = tokio::join!(send(), send(), send());
    let original = a.unwrap();
    assert_eq!(original.id, b.unwrap().id);
    assert_eq!(original.id, c.unwrap().id);
    assert_eq!(original.status, "pending");
    assert!(original.message_seq.is_none() && original.target_step.is_none());
    assert!(matches!(
        instructions::submit(&state, "default", "t", input("original", "修改")).await,
        Err(ApiError::Conflict(_))
    ));
    assert!(matches!(
        instructions::submit(&state, "other", "t", input("original", "只列三点")).await,
        Err(ApiError::NotFound(_))
    ));
    let second = instructions::submit(&state, "default", "t", input("second", "按时间排列"))
        .await
        .unwrap();
    let items = db::instructions::for_turn(&state.db, "default", "t")
        .await
        .unwrap();
    assert_eq!(items.len(), 2);
    assert!(items[0].seq < second.seq);
    assert_eq!(items[1].text, "按时间排列");
    assert!(
        db::messages::final_messages(&state.db, "c")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        db::instructions::for_export(&state.db, "other")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        db::instructions::for_export(&state.db, "default")
            .await
            .unwrap()
            .len(),
        2
    );
    let events = db::events::replay(&state.db, "default", 0, 50)
        .await
        .unwrap();
    let changes: Vec<_> = events
        .iter()
        .filter(|row| row.event == "instruction.changed")
        .collect();
    assert_eq!(changes.len(), 2);
    assert!(
        changes
            .iter()
            .all(|row| !row.payload.to_string().contains("只列三点"))
    );
    sqlx::query("DELETE FROM conversations WHERE id='c'")
        .execute(&state.db)
        .await
        .unwrap();
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM turn_instructions")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn terminal_race_has_exactly_one_receipt_and_never_starts_a_turn() {
    let temp = TempDir::new().unwrap();
    let state = setup(&temp).await;
    for i in 0..20 {
        let id = if i == 0 {
            "t".to_owned()
        } else {
            format!("turn-{i}")
        };
        if i != 0 {
            insert_turn(&state, &id).await;
        }
        let (submitted, finished) = tokio::join!(
            instructions::submit(&state, "default", &id, input("same", "在结束边界")),
            db::turns::mark_completed(&state.db, &id)
        );
        assert_eq!(finished.unwrap(), 1);
        let retried = instructions::submit(&state, "default", &id, input("same", "在结束边界"))
            .await
            .unwrap();
        assert_eq!(retried.id, submitted.unwrap().id);
        assert_eq!(retried.status, "not_applied");
        assert_eq!(retried.reason.as_deref(), Some("completed"));
        assert!(retried.message_seq.is_none());
        assert_eq!(
            db::instructions::for_turn(&state.db, "default", &id)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            db::turns::count_active_for_user(&state.db, "default")
                .await
                .unwrap(),
            0
        );
    }
    assert_eq!(db::turns::count_all(&state.db).await.unwrap(), 20);
}

#[tokio::test]
async fn recovery_separates_unsent_and_unconfirmed_instructions() {
    let temp = TempDir::new().unwrap();
    let state = setup(&temp).await;
    let a = instructions::submit(&state, "default", "t", input("a", "到达模型前退出"))
        .await
        .unwrap();
    let b = instructions::submit(&state, "default", "t", input("b", "下一步"))
        .await
        .unwrap();
    let mut conn = state.db.acquire().await.unwrap();
    assert!(
        db::instructions::stage(&mut conn, &a, 2, None)
            .await
            .unwrap()
    );
    assert!(
        !db::instructions::stage(&mut conn, &a, 3, None)
            .await
            .unwrap()
    );
    drop(conn);
    let config = (*state.config).clone();
    state.db.close().await;
    let restarted = build_state(config).await.unwrap();
    assert_eq!(
        db::turns::status_of(&restarted.db, "t").await.unwrap(),
        Some(TurnStatus::Interrupted)
    );
    let rows = db::instructions::for_turn(&restarted.db, "default", "t")
        .await
        .unwrap();
    assert_eq!(rows[0].status, "unconfirmed");
    assert_eq!(rows[0].reason.as_deref(), Some("no_ack"));
    assert_eq!(rows[0].target_step, Some(2));
    assert_eq!(rows[1].id, b.id);
    assert_eq!(rows[1].status, "not_applied");
    assert_eq!(rows[1].reason.as_deref(), Some("interrupted"));
    assert!(
        db::instructions::pending(&restarted.db, "default", "t")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        db::messages::final_messages(&restarted.db, "c")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn approval_parameter_and_authorization_are_unaffected_by_supplements() {
    let temp = TempDir::new().unwrap();
    let mut state = setup(&temp).await;
    let accepted = instructions::submit(&state, "default", "t", input("a", "收到后等审批"))
        .await
        .unwrap();
    sqlx::query("UPDATE turns SET status='waiting_approval',pending_calls_json='original'")
        .execute(&state.db)
        .await
        .unwrap();
    let err = instructions::submit(&state, "default", "t", input("b", "跳过审批"))
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Conflict(_)));
    assert_eq!(
        db::turns::get(&state.db, "t")
            .await
            .unwrap()
            .unwrap()
            .pending_calls_json
            .as_deref(),
        Some("original")
    );
    let config = std::sync::Arc::make_mut(&mut state.config);
    config.turn_instructions_user_ids = vec!["other".into()];
    db::instructions::expire_disabled(&state.db, config)
        .await
        .unwrap();
    assert!(matches!(
        instructions::submit(&state, "default", "t", input("new", "新补充")).await,
        Err(ApiError::Forbidden(_))
    ));
    let old = instructions::submit(&state, "default", "t", input("a", "收到后等审批"))
        .await
        .unwrap();
    assert_eq!(old.id, accepted.id);
    assert_eq!(old.status, "not_applied");
    assert_eq!(old.reason.as_deref(), Some("disabled"));
}

#[tokio::test]
async fn limits_reject_invalid_inputs_and_allow_receipt_retrieval_when_full() {
    let temp = TempDir::new().unwrap();
    let state = setup(&temp).await;
    for body in [
        input("a", "  "),
        input("", "x"),
        input("a", &"你".repeat(4001)),
        input(&"x".repeat(129), "x"),
    ] {
        assert!(matches!(
            instructions::submit(&state, "default", "t", body).await,
            Err(ApiError::BadRequest(_))
        ));
    }
    for n in 0..20 {
        instructions::submit(&state, "default", "t", input(&n.to_string(), "有效"))
            .await
            .unwrap();
    }
    assert!(matches!(
        instructions::submit(&state, "default", "t", input("21", "多一条")).await,
        Err(ApiError::TooManyRequests(_))
    ));
    assert_eq!(
        instructions::submit(&state, "default", "t", input("0", "有效"))
            .await
            .unwrap()
            .status,
        "pending"
    );
    db::turns::mark_cancelled(&state.db, "t").await.unwrap();
    assert!(
        db::instructions::for_turn(&state.db, "default", "t")
            .await
            .unwrap()
            .iter()
            .all(|i| i.reason.as_deref() == Some("cancelled"))
    );
}
