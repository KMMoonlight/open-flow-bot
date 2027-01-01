use std::sync::{Arc, Mutex};

use personal_agent_backend::agent::runtime::{AgentRuntime, TurnQueue};
use personal_agent_backend::config::Config;
use personal_agent_backend::db::{self, status::TurnStatus};
use personal_agent_backend::services::conversation_queue::{
    self, Change, Input, QueueError, QueueResponse, dispatcher::reconcile,
};
use personal_agent_backend::state::{AppState, build_state};

#[derive(Default)]
struct Recorder(Mutex<Vec<String>>);
impl TurnQueue for Recorder {
    fn enqueue(&self, _: &Arc<AgentRuntime>, turn_id: String) {
        self.0.lock().unwrap().push(turn_id);
    }
}

async fn start(dir: &tempfile::TempDir) -> (AppState, Arc<Recorder>) {
    let mut config = Config::build(dir.path().into()).unwrap();
    config.model_provider = "mock".into();
    config.conversation_queue_enabled = true;
    config.conversation_queue_user_ids.clear();
    config.conversation_queue_dispatch = true;
    config.max_concurrent_turns_per_user = 1;
    let mut state = build_state(config).await.unwrap();
    let recorder = Arc::new(Recorder::default());
    state.runtime = AgentRuntime::with_queue(
        state.db.clone(),
        state.config.clone(),
        state.bus.clone(),
        state.runtime.providers.clone(),
        state.otel.clone(),
        state.runtime.registry.clone(),
        recorder.clone(),
    );
    (state, recorder)
}

async fn create(state: &AppState, id: &str) {
    db::conversations::create(
        &state.db,
        id,
        "default",
        "default",
        "fixture",
        &db::now_iso(),
    )
    .await
    .unwrap();
}

fn add(text: &str) -> Change {
    Change::Add(Input {
        timezone: None,
        require_review: false,
        model_choice: None,
        client_msg_id: text.into(),
        text: text.into(),
        attachments: vec![],
    })
}

async fn change(state: &AppState, cid: &str, op: Change) -> QueueResponse {
    conversation_queue::mutate(state, "default", cid, op)
        .await
        .unwrap()
}

async fn get(state: &AppState, cid: &str) -> QueueResponse {
    conversation_queue::get(state, "default", cid)
        .await
        .unwrap()
}

async fn replay(state: &AppState) {
    let (a, b) = tokio::join!(reconcile(state), reconcile(state));
    a.unwrap();
    b.unwrap();
}

#[tokio::test]
async fn queued_chat_preserves_schedule_timezone_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (state, _) = start(&dir).await;
    create(&state, "schedule").await;
    let Change::Add(mut input) = add("每周五上午9点核对进度") else {
        unreachable!()
    };
    input.timezone = Some("Asia/Shanghai".into());
    change(&state, "schedule", Change::Add(input)).await;
    state.db.close().await;
    let (state, recorded) = start(&dir).await;
    replay(&state).await;
    let id = recorded.0.lock().unwrap()[0].clone();
    let saved = db::turns::get(&state.db, &id).await.unwrap().unwrap();
    let progress: serde_json::Value =
        serde_json::from_str(saved.pending_calls_json.as_deref().unwrap()).unwrap();
    assert_eq!(progress["next_step_v1"]["chat_timezone"], "Asia/Shanghai");
}

#[tokio::test]
async fn q08_rollback_before_commit_and_restart_before_model_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let (state, recorded) = start(&dir).await;
    create(&state, "crash").await;
    let initial = change(&state, "crash", add("first")).await;
    let item = initial.receipt.unwrap().id;
    change(&state, "crash", add("second")).await;

    sqlx::query(
        "CREATE TRIGGER fail_claim BEFORE UPDATE OF turn_id ON queue_items
        BEGIN SELECT RAISE(ABORT, 'test crash'); END",
    )
    .execute(&state.db)
    .await
    .unwrap();
    reconcile(&state).await.unwrap();
    assert!(recorded.0.lock().unwrap().is_empty());
    for table in ["turns", "messages", "message_attachments"] {
        let n: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
            .fetch_one(&state.db)
            .await
            .unwrap();
        assert_eq!(n, 0);
    }
    assert_eq!(get(&state, "crash").await.items.len(), 2);
    sqlx::query("DROP TRIGGER fail_claim")
        .execute(&state.db)
        .await
        .unwrap();
    state.db.close().await;

    let (state, recorded) = start(&dir).await;
    replay(&state).await;
    let id = recorded.0.lock().unwrap()[0].clone();
    assert_eq!(recorded.0.lock().unwrap().len(), 1);
    let saved = db::turns::get(&state.db, &id).await.unwrap().unwrap();
    assert_eq!(saved.status, TurnStatus::Queued);
    assert!(saved.pending_calls_json.unwrap().contains("after_seq"));
    let original = change(&state, "crash", add("first")).await.receipt.unwrap();
    assert_eq!(original.id, item);
    assert_eq!(original.turn_id.as_deref(), Some(id.as_str()));
    state.db.close().await;

    let (state, recorded) = start(&dir).await;
    replay(&state).await;
    let snapshot = get(&state, "crash").await;
    assert_eq!(snapshot.pause_reason.as_deref(), Some("interrupted"));
    assert_eq!(snapshot.items.len(), 1);
    assert_eq!(snapshot.items[0].text, "second");
    assert!(recorded.0.lock().unwrap().is_empty());
    let n: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE turn_id=? AND role='user'")
            .bind(&id)
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(n, 1);
    let late_edit = Change::Edit {
        selection: None,
        id: item,
        revision: 2,
        text: "late".into(),
        attachments: vec![],
    };
    let err = conversation_queue::mutate(&state, "default", "crash", late_edit)
        .await
        .unwrap_err();
    assert!(matches!(err, QueueError::Dispatched(turn) if turn == id));
    change(&state, "crash", Change::Resume(snapshot.revision)).await;
    replay(&state).await;
    assert_eq!(recorded.0.lock().unwrap().len(), 1);
    assert!(get(&state, "crash").await.items.is_empty());
}

#[tokio::test]
async fn q01_duplicate_wakes_and_q09_shared_capacity() {
    let dir = tempfile::tempdir().unwrap();
    let (state, recorded) = start(&dir).await;
    for cid in ["a", "b"] {
        create(&state, cid).await;
        change(&state, cid, add("first")).await;
        change(&state, cid, add("second")).await;
    }
    for i in 0..4 {
        replay(&state).await;
        assert_eq!(
            db::turns::count_active_for_user(&state.db, "default")
                .await
                .unwrap(),
            1
        );
        let id = recorded.0.lock().unwrap()[i].clone();
        let row = db::turns::get(&state.db, &id).await.unwrap().unwrap();
        let count = get(&state, &row.conversation_id).await.items.len();
        let expected = if count == 1 { "first" } else { "second" };
        assert_eq!(row.client_msg_id.as_deref(), Some(expected));
        replay(&state).await;
        assert_eq!(recorded.0.lock().unwrap().len(), i + 1);
        assert_eq!(db::turns::mark_running(&state.db, &id).await.unwrap(), 1);
        assert_eq!(db::turns::mark_completed(&state.db, &id).await.unwrap(), 1);
        assert_eq!(db::turns::mark_cancelled(&state.db, &id).await.unwrap(), 0);
        assert_eq!(
            db::turns::cancel(&state.db, &id, &db::now_iso(), true)
                .await
                .unwrap(),
            0
        );
    }
    replay(&state).await;
    assert_eq!(recorded.0.lock().unwrap().len(), 4);
    assert_eq!(
        db::turns::count_active_for_user(&state.db, "default")
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn q05_missing_predecessor_and_disabled_owner_are_not_dispatched() {
    let dir = tempfile::tempdir().unwrap();
    let (state, recorded) = start(&dir).await;
    create(&state, "c").await;
    change(&state, "c", add("first")).await;
    sqlx::query("UPDATE conversation_queues SET predecessor_id='lost'")
        .execute(&state.db)
        .await
        .unwrap();
    replay(&state).await;
    let snapshot = get(&state, "c").await;
    assert_eq!(snapshot.pause_reason.as_deref(), Some("unknown"));
    change(&state, "c", Change::Resume(snapshot.revision)).await;
    sqlx::query("UPDATE users SET disabled_at='now' WHERE id='default'")
        .execute(&state.db)
        .await
        .unwrap();
    replay(&state).await;
    assert_eq!(
        get(&state, "c").await.pause_reason.as_deref(),
        Some("permission")
    );
    assert!(recorded.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn capacity_and_input_limits_are_checked_before_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let (state, recorded) = start(&dir).await;
    create(&state, "c").await;
    for body in [
        add(" "),
        Change::Add(Input {
            timezone: None,
            require_review: false,
            model_choice: None,
            client_msg_id: "test".into(),
            text: "x".repeat(32_001),
            attachments: vec![],
        }),
    ] {
        assert!(matches!(
            conversation_queue::mutate(&state, "default", "c", body).await,
            Err(QueueError::Invalid(_))
        ));
    }
    for i in 0..20 {
        change(&state, "c", add(&format!("item-{i}"))).await;
    }
    assert!(matches!(
        conversation_queue::mutate(&state, "default", "c", add("overflow")).await,
        Err(QueueError::Full)
    ));
    assert_eq!(change(&state, "c", add("item-1")).await.revision, 20);
    change(&state, "c", Change::Pause(20)).await;
    replay(&state).await;
    assert!(recorded.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn trial_scope_and_dispatch_switch_never_hide_or_run_frozen_work() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, recorded) = start(&dir).await;
    create(&state, "scope").await;
    Arc::make_mut(&mut state.config).conversation_queue_user_ids = vec!["default".into()];
    change(&state, "scope", add("saved")).await;
    Arc::make_mut(&mut state.config).conversation_queue_dispatch = false;
    let snapshot = get(&state, "scope").await;
    assert!(snapshot.enabled && !snapshot.dispatch_enabled);
    let second = change(&state, "scope", add("hold")).await;
    replay(&state).await;
    assert!(recorded.0.lock().unwrap().is_empty());
    let config = Arc::make_mut(&mut state.config);
    config.conversation_queue_dispatch = true;
    config.conversation_queue_user_ids = vec!["other".into()];
    replay(&state).await;
    let frozen = get(&state, "scope").await;
    assert!(!frozen.enabled && !frozen.dispatch_enabled);
    assert_eq!(frozen.items.len(), 2);
    assert!(matches!(
        conversation_queue::mutate(&state, "default", "scope", add("denied")).await,
        Err(QueueError::Disabled)
    ));
    assert!(recorded.0.lock().unwrap().is_empty());
    let cleared = change(&state, "scope", Change::Clear(second.revision)).await;
    assert!(cleared.items.is_empty());
    Arc::make_mut(&mut state.config)
        .conversation_queue_user_ids
        .clear();
    replay(&state).await;
    assert!(recorded.0.lock().unwrap().is_empty());
    assert!(
        change(&state, "scope", add("saved"))
            .await
            .receipt
            .unwrap()
            .withdrawn
    );
    sqlx::query("UPDATE queue_items SET finished_at = '2000-01-01T00:00:00.000Z'")
        .execute(&state.db)
        .await
        .unwrap();
    let fresh = change(&state, "scope", add("saved")).await;
    assert!(!fresh.receipt.unwrap().withdrawn);
    assert_eq!(fresh.items.len(), 1);
}

#[tokio::test]
async fn failure_reason_survives_edit_and_withdraw_until_explicit_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let (state, recorded) = start(&dir).await;
    create(&state, "failure").await;
    for text in ["current", "next", "last"] {
        change(&state, "failure", add(text)).await;
    }
    replay(&state).await;
    let id = recorded.0.lock().unwrap()[0].clone();
    db::turns::mark_failed(&state.db, &id, "fixture")
        .await
        .unwrap();
    replay(&state).await;
    let paused = get(&state, "failure").await;
    let next = paused.items[0].id.clone();
    let edited = change(
        &state,
        "failure",
        Change::Edit {
            selection: None,
            id: next.clone(),
            revision: paused.revision,
            text: "revised".into(),
            attachments: vec![],
        },
    )
    .await;
    assert_eq!(edited.pause_reason.as_deref(), Some("failed"));
    let withdrawn = change(
        &state,
        "failure",
        Change::Withdraw {
            id: next,
            revision: edited.revision,
        },
    )
    .await;
    assert_eq!(withdrawn.pause_reason.as_deref(), Some("failed"));
    replay(&state).await;
    assert_eq!(recorded.0.lock().unwrap().len(), 1);
    change(&state, "failure", Change::Resume(withdrawn.revision)).await;
    replay(&state).await;
    assert_eq!(recorded.0.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_later_external_turn_cannot_silently_replace_the_confirmed_predecessor() {
    let dir = tempfile::tempdir().unwrap();
    let (state, recorded) = start(&dir).await;
    create(&state, "external").await;
    change(&state, "external", add("current")).await;
    change(&state, "external", add("follow-up")).await;
    replay(&state).await;
    let first = recorded.0.lock().unwrap()[0].clone();
    db::turns::mark_running(&state.db, &first).await.unwrap();
    db::turns::mark_completed(&state.db, &first).await.unwrap();
    sqlx::query(
        "INSERT INTO turns(id,conversation_id,status,origin,created_at)
         VALUES('external-turn','external','failed','webhook','now')",
    )
    .execute(&state.db)
    .await
    .unwrap();
    replay(&state).await;
    let paused = get(&state, "external").await;
    assert_eq!(paused.pause_reason.as_deref(), Some("unknown"));
    assert_eq!(paused.items.len(), 1);
    assert_eq!(recorded.0.lock().unwrap().len(), 1);
    change(&state, "external", Change::Resume(paused.revision)).await;
    replay(&state).await;
    assert_eq!(recorded.0.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn confirmation_only_applies_to_the_reviewed_result_while_waiting_for_capacity() {
    let dir = tempfile::tempdir().unwrap();
    let (state, recorded) = start(&dir).await;
    create(&state, "review").await;
    create(&state, "other").await;
    change(&state, "review", add("current")).await;
    change(&state, "review", add("next")).await;
    replay(&state).await;
    let first = recorded.0.lock().unwrap()[0].clone();
    db::turns::mark_failed(&state.db, &first, "reviewed")
        .await
        .unwrap();
    change(&state, "other", add("occupy capacity")).await;
    replay(&state).await;
    let held = recorded.0.lock().unwrap()[1].clone();
    let paused = get(&state, "review").await;
    assert_eq!(paused.pause_reason.as_deref(), Some("failed"));
    change(&state, "review", Change::Resume(paused.revision)).await;
    replay(&state).await;
    assert_eq!(recorded.0.lock().unwrap().len(), 2);

    db::turns::mark_running(&state.db, &held).await.unwrap();
    db::turns::mark_completed(&state.db, &held).await.unwrap();
    sqlx::query(
        "INSERT INTO turns(id,conversation_id,status,origin,created_at)
         VALUES('unreviewed','review','failed','webhook','now')",
    )
    .execute(&state.db)
    .await
    .unwrap();
    replay(&state).await;
    let blocked = get(&state, "review").await;
    assert_eq!(blocked.pause_reason.as_deref(), Some("unknown"));
    assert_eq!(blocked.predecessor_id.as_deref(), Some("unreviewed"));
    assert_eq!(blocked.items.len(), 1);
    assert_eq!(recorded.0.lock().unwrap().len(), 2);
    change(&state, "review", Change::Resume(blocked.revision)).await;
    replay(&state).await;
    assert_eq!(recorded.0.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn manual_pause_cannot_hide_a_new_failure_or_confirm_it_in_advance() {
    let dir = tempfile::tempdir().unwrap();
    let (state, recorded) = start(&dir).await;
    create(&state, "manual").await;
    for text in ["current", "next", "last"] {
        change(&state, "manual", add(text)).await;
    }
    replay(&state).await;
    let id = recorded.0.lock().unwrap()[0].clone();
    let active = get(&state, "manual").await;
    let manual = change(&state, "manual", Change::Pause(active.revision)).await;
    db::turns::mark_failed(&state.db, &id, "fixture")
        .await
        .unwrap();
    replay(&state).await;
    let failed = get(&state, "manual").await;
    assert_eq!(failed.pause_reason.as_deref(), Some("failed"));
    assert!(matches!(
        conversation_queue::mutate(&state, "default", "manual", Change::Resume(manual.revision))
            .await,
        Err(QueueError::Conflict(_))
    ));
    change(&state, "manual", Change::Resume(failed.revision)).await;
    replay(&state).await;
    let second = recorded.0.lock().unwrap()[1].clone();
    db::turns::mark_failed(&state.db, &second, "again")
        .await
        .unwrap();
    replay(&state).await;
    let blocked = get(&state, "manual").await;
    assert_eq!(blocked.pause_reason.as_deref(), Some("failed"));
    assert_eq!(blocked.predecessor_id.as_deref(), Some(second.as_str()));
    assert_eq!(blocked.items.len(), 1);
    assert_eq!(recorded.0.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn draft_lookup_is_scoped_read_only_and_survives_dispatch() {
    use conversation_queue::{DraftLookup, resolve_draft};
    let dir = tempfile::tempdir().unwrap();
    let (s, recorded) = start(&dir).await;
    create(&s, "chat").await;
    create(&s, "other").await;
    let lookup = |cid: &str| DraftLookup {
        conversation_id: Some(cid.into()),
        client_msg_id: Some("hello".into()),
        files: vec!["missing".into()],
        ..Default::default()
    };
    let receipt = resolve_draft(&s, "default", lookup("chat")).await.unwrap();
    assert!(receipt.available.is_empty());
    assert_eq!(receipt.state, "missing");
    let queued = change(&s, "chat", add("hello")).await;
    let receipt = resolve_draft(&s, "default", lookup("chat")).await.unwrap();
    assert_eq!(receipt.state, "queued");
    assert_eq!(receipt.item_id, Some(queued.items[0].id.clone()));
    assert_eq!(get(&s, "chat").await.revision, queued.revision);
    assert!(matches!(
        resolve_draft(&s, "unrelated", lookup("chat")).await,
        Err(QueueError::Missing)
    ));
    assert_eq!(
        resolve_draft(&s, "default", lookup("other"))
            .await
            .unwrap()
            .state,
        "missing"
    );
    let second = change(&s, "other", add("hello")).await;
    change(
        &s,
        "other",
        Change::Withdraw {
            id: second.items[0].id.clone(),
            revision: second.revision,
        },
    )
    .await;
    assert_eq!(
        resolve_draft(&s, "default", lookup("other"))
            .await
            .unwrap()
            .state,
        "withdrawn"
    );
    assert!(recorded.0.lock().unwrap().is_empty());
    replay(&s).await;
    let receipt = resolve_draft(&s, "default", lookup("chat")).await.unwrap();
    assert_eq!(receipt.state, "turn");
    assert_eq!(receipt.turn_id.as_ref(), recorded.0.lock().unwrap().first());
    let other_turn = DraftLookup {
        instruction_for: receipt.turn_id,
        ..lookup("other")
    };
    assert!(matches!(
        resolve_draft(&s, "default", other_turn).await,
        Err(QueueError::Missing)
    ));
    assert_eq!(recorded.0.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn user_quota_updates_queue_capacity_without_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (state, recorded) = start(&dir).await;
    for cid in ["a", "b", "c"] {
        create(&state, cid).await;
        change(&state, cid, add("one")).await;
    }
    replay(&state).await;
    assert_eq!(recorded.0.lock().unwrap().len(), 1);
    let quota = |concurrency| {
        db::account_limits::set_quota(
            &state.db,
            "default",
            db::account_limits::UserQuota {
                concurrency,
                storage_bytes: None,
            },
        )
    };
    quota(Some(2)).await.unwrap();
    replay(&state).await;
    assert_eq!(recorded.0.lock().unwrap().len(), 2);
    quota(None).await.unwrap();
    replay(&state).await;
    assert_eq!(recorded.0.lock().unwrap().len(), 2);
    assert_eq!(
        db::turns::count_active_for_user(&state.db, "default")
            .await
            .unwrap(),
        2
    );
}
