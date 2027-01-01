use std::sync::{Arc, LazyLock};

use serde_json::{Value, json};
use sqlx::SqlitePool;
use thiserror::Error;
use tokio::sync::Mutex;

use crate::agent::runtime::AgentRuntime;
use crate::db::now_iso;
use crate::db::status::TurnStatus;
use crate::services::{hooks, json_schema, notifications, push};

#[derive(Debug, Error)]
pub enum SubagentError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("{0}")]
    Runtime(String),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SubagentCancelView {
    pub id: String,
    pub child_conversation_id: String,
    pub goal: String,
    pub result: Option<String>,
    pub status: String,
    pub finished_at: Option<String>,
    #[ts(type = "unknown")]
    pub result_json: Option<Value>,
    #[ts(type = "unknown")]
    pub worktree: Option<Value>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SubagentResult {
    pub id: String,
    pub child_conversation_id: String,
    pub status: String,
    pub output: String,
    pub output_json: Option<Value>,
    pub error: Option<String>,
    pub worktree: Option<Value>,
}

#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
pub struct SubagentResultView {
    pub id: String,
    pub child_conversation_id: String,
    pub status: String,
    pub output: String,
    #[ts(type = "unknown")]
    pub output_json: Option<Value>,
    pub error: Option<String>,
    #[ts(type = "unknown")]
    pub worktree: Option<Value>,
}

impl SubagentResult {
    pub fn view(&self) -> SubagentResultView {
        SubagentResultView {
            id: self.id.clone(),
            child_conversation_id: self.child_conversation_id.clone(),
            status: self.status.clone(),
            output: self.output.clone(),
            output_json: self.output_json.clone(),
            error: self.error.clone(),
            worktree: self.worktree.clone(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "child_conversation_id": self.child_conversation_id,
            "status": self.status,
            "output": self.output,
            "output_json": self.output_json,
            "error": self.error,
            "worktree": self.worktree,
        })
    }
}

#[derive(Clone, Debug)]
struct WorktreeRef {
    name: String,
    path: String,
    branch: String,
    base: String,
}

impl WorktreeRef {
    fn to_json(&self) -> Value {
        json!({
            "path": self.path,
            "branch": self.branch,
            "commits": 0,
            "dirty": false,
        })
    }
}

fn run_status_is_terminal(status: &str) -> bool {
    ["completed", "failed", "cancelled", "interrupted"].contains(&status)
}

static CREATE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

#[derive(Clone, Debug)]
pub struct SubagentTask {
    pub goal: String,
    pub context: Option<String>,
    pub output_schema: Option<Value>,
}

impl SubagentTask {
    fn composed_goal(&self) -> String {
        match self
            .context
            .as_deref()
            .map(str::trim)
            .filter(|context| !context.is_empty())
        {
            Some(context) => format!("{}\n\n## Context\n{context}", self.goal.trim()),
            None => self.goal.trim().to_string(),
        }
    }

    fn check(&self, index: usize) -> Result<(), SubagentError> {
        let goal = self.composed_goal();
        if goal.is_empty() {
            return Err(SubagentError::Invalid(format!(
                "tasks[{index}].goal is required"
            )));
        }
        if goal.chars().count() > 20_000 {
            return Err(SubagentError::Invalid(format!(
                "tasks[{index}] goal is too long"
            )));
        }
        if let Some(schema) = &self.output_schema {
            json_schema::check_schema(schema).map_err(|error| {
                SubagentError::Invalid(format!("tasks[{index}].output_schema: {error}"))
            })?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub struct ParentScope<'a> {
    pub parent_conversation_id: Option<&'a str>,
    pub parent_turn_id: Option<&'a str>,
    pub user_id: &'a str,
    pub bot_id: &'a str,
}

tokio::task_local! {static CHILD_SLOT: (usize,bool);}

pub async fn run_tasks(
    runtime: &Arc<AgentRuntime>,
    db: &SqlitePool,
    tasks: &[SubagentTask],
    scope: ParentScope<'_>,
    background: bool,
) -> Result<Vec<Result<SubagentResult, SubagentError>>, SubagentError> {
    if tasks.is_empty() {
        return Err(SubagentError::Invalid("请至少添加一个任务".into()));
    }
    if tasks.len() > 10 {
        return Err(SubagentError::Invalid(
            "at most 10 subagent tasks per call".into(),
        ));
    }
    for (index, task) in tasks.iter().enumerate() {
        task.check(index)?;
    }
    let futures = tasks.iter().enumerate().map(|(index, task)| {
        let goal = task.composed_goal();
        let schema = task.output_schema.clone();
        CHILD_SLOT.scope((index, tasks.len() > 1), async move {
            if background {
                start_background_subagent(runtime, db, &goal, scope, schema.as_ref()).await
            } else {
                run_subagent(runtime, db, &goal, scope, schema.as_ref()).await
            }
        })
    });
    Ok(futures_util::future::join_all(futures).await)
}

struct CreatedRun {
    run_id: String,
    child_conversation_id: String,
    child_turn_id: String,
    parent_turn_id: Option<String>,
    parent_conversation_id: Option<String>,
    user_id: String,
    bot_id: String,
    goal: String,
    output_schema: Option<Value>,
    worktree: Option<WorktreeRef>,
}

pub async fn run_subagent(
    runtime: &Arc<AgentRuntime>,
    db: &SqlitePool,
    goal: &str,
    scope: ParentScope<'_>,
    output_schema: Option<&Value>,
) -> Result<SubagentResult, SubagentError> {
    let created = create_run(runtime, db, goal, scope, output_schema).await?;
    drive_created(runtime, db, created, true, false).await
}

pub async fn start_background_subagent(
    runtime: &Arc<AgentRuntime>,
    db: &SqlitePool,
    goal: &str,
    scope: ParentScope<'_>,
    output_schema: Option<&Value>,
) -> Result<SubagentResult, SubagentError> {
    let created = create_run(runtime, db, goal, scope, output_schema).await?;
    let run_id = created.run_id.clone();
    let child_id = created.child_conversation_id.clone();
    let worktree = created.worktree.as_ref().map(WorktreeRef::to_json);
    spawn_drive(runtime.clone(), db.clone(), created);
    Ok(SubagentResult {
        id: run_id,
        child_conversation_id: child_id,
        status: "running".into(),
        output: String::new(),
        output_json: None,
        error: None,
        worktree,
    })
}

fn spawn_drive(runtime: Arc<AgentRuntime>, db: SqlitePool, created: CreatedRun) {
    tokio::spawn(async move {
        if let Err(error) = drive_created(&runtime, &db, created, false, true).await {
            tracing::error!(%error, "background subagent failed");
        }
    });
}

async fn create_run(
    runtime: &Arc<AgentRuntime>,
    db: &SqlitePool,
    goal: &str,
    scope: ParentScope<'_>,
    output_schema: Option<&Value>,
) -> Result<CreatedRun, SubagentError> {
    let goal = goal.trim();
    if goal.is_empty() {
        return Err(SubagentError::Invalid("goal is required".into()));
    }
    if goal.chars().count() > 20_000 {
        return Err(SubagentError::Invalid("goal is too long".into()));
    }
    let output_schema = match output_schema {
        Some(schema) => {
            json_schema::check_schema(schema).map_err(SubagentError::Invalid)?;
            Some(schema.clone())
        }
        None => None,
    };
    let create_guard = CREATE_LOCK.lock().await;
    let (slot, parallel) = CHILD_SLOT.try_with(|s| *s).unwrap_or_default();
    let key = crate::agent::turn::execute::REQUEST_ID
        .try_with(|id| format!("{id}:{slot}"))
        .ok();
    if let Some(parent) = scope.parent_turn_id {
        if crate::db::turns::cancel_requested(db, parent).await? == Some(1) {
            return Err(SubagentError::Invalid("主任务已停止".into()));
        }
        if let Some(key)=key.as_ref() && let Some(run_id)=sqlx::query_scalar::<_,String>("SELECT id FROM subagent_runs WHERE request_key=? AND parent_turn_id=? AND user_id=? AND bot_id=?").bind(key).bind(parent).bind(scope.user_id).bind(scope.bot_id).fetch_optional(db).await?{
            return reopen(db,&run_id).await;
        }
    }
    let depth: i64 = if let Some(parent_turn_id) = scope.parent_turn_id {
        crate::db::subagents::depth_of_child_turn(db, parent_turn_id)
            .await?
            .unwrap_or(0)
            + 1
    } else {
        0
    };
    if depth > runtime.config.max_subagent_depth as i64 {
        return Err(SubagentError::Invalid(format!(
            "subagent depth limit exceeded ({depth}/{})",
            runtime.config.max_subagent_depth
        )));
    }
    if let Some(parent_turn_id) = scope.parent_turn_id {
        let count = crate::db::subagents::count_for_parent_turn(db, parent_turn_id).await?;
        if count >= runtime.config.max_subagent_runs_per_turn as i64 {
            return Err(SubagentError::Invalid(
                "subagent run limit for this turn exceeded".into(),
            ));
        }
    }
    let child_id = uuid::Uuid::new_v4().simple().to_string();
    let turn_id = uuid::Uuid::new_v4().simple().to_string();
    let run_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    let origin: String = if let Some(parent_turn_id) = scope.parent_turn_id {
        crate::db::turns::origin_of(db, parent_turn_id)
            .await?
            .unwrap_or_else(|| "interactive".into())
    } else {
        "interactive".into()
    };
    let title: String = goal
        .lines()
        .next()
        .unwrap_or("subagent")
        .chars()
        .take(80)
        .collect();
    crate::db::conversations::create(
        db,
        &child_id,
        scope.user_id,
        scope.bot_id,
        &format!("Subagent · {title}"),
        &created,
    )
    .await?;
    let client_msg_id = format!("subagent:{turn_id}");
    crate::db::turns::insert_queued(
        db,
        crate::db::turns::NewTurn {
            id: &turn_id,
            conversation_id: &child_id,
            user_id: scope.user_id,
            bot_id: scope.bot_id,
            client_msg_id: Some(&client_msg_id),
            origin: &origin,
            system_prompt: None,
            provider_override: None,
            model_override: None,
            created_at: &created,
        },
    )
    .await?;
    let turn = crate::db::turns::get(db, &turn_id)
        .await?
        .ok_or_else(|| sqlx::Error::RowNotFound)?;
    let schema_json = output_schema.as_ref().map(|schema| schema.to_string());
    crate::db::subagents::insert_run(
        db,
        crate::db::subagents::RunInsert {
            id: &run_id,
            user_id: scope.user_id,
            bot_id: scope.bot_id,
            parent_conversation_id: scope.parent_conversation_id.unwrap_or(&child_id),
            child_conversation_id: &child_id,
            child_turn_id: &turn_id,
            parent_turn_id: scope.parent_turn_id,
            depth,
            goal,
            output_schema: schema_json.as_deref(),
            created_at: &created,
        },
    )
    .await?;
    drop(create_guard);
    let development = parallel
        && [
            "开发",
            "实现",
            "修改",
            "代码",
            "编写",
            "implement",
            "edit",
            "fix",
            "code",
        ]
        .iter()
        .any(|k| goal.to_lowercase().contains(k));
    let isolate = runtime.config.subagent_worktree_isolation || development;
    let worktree = if isolate && depth <= 1 {
        create_worktree(runtime, db, &run_id, &turn_id, scope.user_id).await
    } else {
        None
    };
    if isolate && worktree.is_none() {
        sqlx::query("INSERT INTO task_state(turn_id,readonly) VALUES(?,1) ON CONFLICT(turn_id) DO UPDATE SET readonly=1").bind(&turn_id).execute(db).await?;
    }
    let child_goal = match &output_schema {
        Some(schema) => format!(
            "{goal}\n\n## Required output\nReturn only a single JSON value that matches this JSON Schema. \
             Do not wrap it in prose or a Markdown fence.\n{}",
            serde_json::to_string_pretty(schema).unwrap_or_default()
        ),
        None => goal.to_string(),
    };
    runtime
        .append_user_message(&turn, &child_goal)
        .await
        .map_err(|error| SubagentError::Runtime(error.to_string()))?;
    crate::agent::turn::ready_to_start(db, &turn_id, None)
        .await
        .or_else(|err| {
            if origin == "interactive" {
                Err(err)
            } else {
                Ok(())
            }
        })?;
    sqlx::query("UPDATE subagent_runs SET request_key=? WHERE id=?")
        .bind(&key)
        .bind(&run_id)
        .execute(db)
        .await?;
    Ok(CreatedRun {
        run_id,
        child_conversation_id: child_id,
        child_turn_id: turn_id,
        parent_turn_id: scope.parent_turn_id.map(str::to_string),
        parent_conversation_id: scope.parent_conversation_id.map(str::to_string),
        user_id: scope.user_id.to_string(),
        bot_id: scope.bot_id.to_string(),
        goal: goal.to_string(),
        output_schema,
        worktree,
    })
}

async fn reopen(db: &SqlitePool, id: &str) -> Result<CreatedRun, SubagentError> {
    use sqlx::Row;
    let r = sqlx::query("SELECT * FROM subagent_runs WHERE id=?")
        .bind(id)
        .fetch_one(db)
        .await?;
    let child: String = r.get("child_turn_id");
    let row = crate::db::turns::get(db, &child)
        .await?
        .ok_or(sqlx::Error::RowNotFound)?;
    if row.status == TurnStatus::Interrupted {
        let cp = crate::agent::turn::Checkpoint::resumable(&row)
            .ok_or_else(|| SubagentError::Invalid("子任务缺少可恢复的位置".into()))?;
        if crate::db::turns::requeue_checkpoint(db, &row, cp.after_seq, None)
            .await?
            .is_none()
        {
            return Err(SubagentError::Invalid(
                "请在子任务中核对未确认的操作".into(),
            ));
        }
    }
    sqlx::query("UPDATE subagent_runs SET status='running',finished_at=NULL WHERE id=? AND status='interrupted'").bind(id).execute(db).await?;
    let worktree = r
        .get::<Option<String>, _>("worktree_path")
        .map(|path| WorktreeRef {
            name: format!("subagent-{id}"),
            branch: r.get("worktree_branch"),
            base: r.get("worktree_base"),
            path,
        });
    Ok(CreatedRun {
        run_id: id.into(),
        child_conversation_id: row.conversation_id,
        child_turn_id: child,
        parent_turn_id: r.get("parent_turn_id"),
        parent_conversation_id: r.get("parent_conversation_id"),
        user_id: row.user_id,
        bot_id: row.bot_id,
        goal: r.get("goal"),
        output_schema: r
            .get::<Option<String>, _>("output_schema")
            .and_then(|s| serde_json::from_str(&s).ok()),
        worktree,
    })
}

pub(crate) async fn restore_background(runtime: &Arc<AgentRuntime>) -> Result<(), sqlx::Error> {
    let ids:Vec<String>=sqlx::query_scalar("SELECT s.id FROM subagent_runs s JOIN tool_runs r ON s.parent_turn_id=r.turn_id AND s.request_key LIKE r.request_id || ':%' JOIN turns t ON t.id=r.turn_id AND t.cancel_requested=0 JOIN users u ON u.id=t.user_id JOIN bots b ON b.id=s.bot_id WHERE s.status='interrupted' AND json_extract(r.call_json,'$.arguments.background')=1 AND r.status='ok' AND u.disabled_at IS NULL AND b.archived_at IS NULL").fetch_all(&runtime.db).await?;
    for id in ids {
        if let Ok(run) = reopen(&runtime.db, &id).await {
            spawn_drive(runtime.clone(), runtime.db.clone(), run)
        }
    }
    Ok(())
}

async fn create_worktree(
    runtime: &Arc<AgentRuntime>,
    db: &SqlitePool,
    run_id: &str,
    turn_id: &str,
    user_id: &str,
) -> Option<WorktreeRef> {
    let name = format!("subagent-{run_id}");
    let value = match runtime
        .registry
        .executor()
        .worktree_create(user_id, &name)
        .await
    {
        Ok(value) => value,
        Err(error) => {
            tracing::info!(%error, "subagent worktree unavailable; limiting child to reads");
            return None;
        }
    };
    let path = value
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let branch = value
        .get("branch")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let base = value
        .get("base")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if path.is_empty() || branch.is_empty() || base.is_empty() {
        return None;
    }
    let turn_update = crate::db::turns::set_workspace_subdir(db, turn_id, &path).await;
    let run_update = crate::db::subagents::set_worktree(db, run_id, &path, &branch, &base).await;
    if let Err(error) = turn_update.and(run_update) {
        tracing::warn!(%error, "failed to persist subagent worktree; limiting child to reads");
        let _ = runtime
            .registry
            .executor()
            .worktree_remove(user_id, &name)
            .await;
        return None;
    }
    Some(WorktreeRef {
        name,
        path,
        branch,
        base,
    })
}

async fn drive_created(
    runtime: &Arc<AgentRuntime>,
    db: &SqlitePool,
    created: CreatedRun,
    watch_parent: bool,
    notify: bool,
) -> Result<SubagentResult, SubagentError> {
    let CreatedRun {
        run_id,
        child_conversation_id: child_id,
        child_turn_id: turn_id,
        parent_turn_id,
        parent_conversation_id,
        user_id,
        bot_id,
        goal,
        output_schema,
        worktree,
    } = created;
    let started = std::time::Instant::now();
    let scope = worktree
        .as_ref()
        .map(|worktree| format!("{user_id}/{}", worktree.path))
        .unwrap_or_else(|| user_id.clone());
    hooks::emit(
        db.clone(),
        runtime.config.clone(),
        runtime.registry.executor().clone(),
        hooks::HookEvent {
            user_id: user_id.clone(),
            bot_id: Some(bot_id.clone()),
            scope: scope.clone(),
            event: "subagent_start",
            data: json!({
                "parent_session_id": parent_conversation_id,
                "parent_turn_id": parent_turn_id,
                "child_session_id": child_id,
                "child_subagent_id": run_id,
                "child_goal": goal,
            }),
        },
    );
    let run_result = tokio::select! {
        result=Box::pin(runtime.run_turn(&turn_id))=>result,
        _=tokio::time::sleep(std::time::Duration::from_secs(35*60))=>{
            crate::db::subagents::cancel_child(db,&turn_id,&run_id).await?;
            Ok(())
        }
    };
    let mut final_turn = crate::db::turns::get(db, &turn_id)
        .await?
        .ok_or(sqlx::Error::RowNotFound)?;
    let mut status = if run_result.is_ok() {
        final_turn.status
    } else {
        TurnStatus::Failed
    };
    if run_result.is_err() && !status.is_terminal() {
        let _ = crate::db::turns::fail_if_active(db, &turn_id, "subagent runtime error").await;
        status = TurnStatus::Failed;
    }

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(35 * 60);
    while !status.is_terminal() {
        if std::time::Instant::now() >= deadline {
            crate::db::subagents::cancel_child(db, &turn_id, &run_id).await?;
            status = TurnStatus::Cancelled;
            break;
        }
        let run_state = crate::db::subagents::status_of(db, &run_id).await?;
        if run_state.as_deref() == Some("cancelled") {
            crate::db::subagents::cancel_child(db, &turn_id, &run_id).await?;
            status = TurnStatus::Cancelled;
            break;
        }
        if watch_parent {
            if let Some(parent_turn_id) = parent_turn_id.as_deref() {
                let parent_cancelled =
                    crate::db::turns::cancel_requested(db, parent_turn_id).await?;
                if parent_cancelled.unwrap_or(0) != 0 {
                    crate::db::subagents::cancel_child(db, &turn_id, &run_id).await?;
                    status = TurnStatus::Cancelled;
                    break;
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        final_turn = crate::db::turns::get(db, &turn_id)
            .await?
            .ok_or(sqlx::Error::RowNotFound)?;
        status = final_turn.status;
    }

    if run_result.is_err() && !status.is_terminal() {
        let _ = crate::db::turns::fail_if_active(db, &turn_id, "subagent runtime error").await;
        status = TurnStatus::Failed;
    }

    let output = crate::db::messages::last_assistant_content(db, &child_id).await?;
    let output = output.unwrap_or_default();
    let mut output_json = None;
    let mut validation_error = None;
    if let (Some(schema), "completed") = (output_schema.as_ref(), status.as_str()) {
        match json_schema::extract_json(&output)
            .and_then(|value| json_schema::validate(schema, &value).map(|()| value))
        {
            Ok(value) => output_json = Some(value),
            Err(message) => {
                status = TurnStatus::Failed;
                validation_error = Some(format!("output does not match schema: {message}"));
            }
        }
    }
    let worktree_json = match &worktree {
        Some(worktree) => Some(
            match runtime
                .registry
                .executor()
                .worktree_status(&user_id, &worktree.name, Some(&worktree.base))
                .await
            {
                Ok(value) => json!({
                    "path": value.get("path").cloned().unwrap_or_else(|| json!(worktree.path)),
                    "branch": value.get("branch").cloned().unwrap_or_else(|| json!(worktree.branch)),
                    "commits": value.get("commits").cloned().unwrap_or_else(|| json!(0)),
                    "dirty": value.get("dirty").cloned().unwrap_or(json!(false)),
                }),
                Err(error) => {
                    tracing::warn!(%error, "failed to read subagent worktree status");
                    worktree.to_json()
                }
            },
        ),
        None => None,
    };
    crate::db::subagents::finish_run(
        db,
        crate::db::subagents::RunFinish {
            id: &run_id,
            status: status.as_str(),
            result: &output,
            result_json: output_json
                .as_ref()
                .map(|value| value.to_string())
                .as_deref(),
            error: validation_error.as_deref(),
            finished_at: &now_iso(),
            worktree_json: worktree_json
                .as_ref()
                .map(|value| value.to_string())
                .as_deref(),
        },
    )
    .await?;
    if notify {
        notify_completion(
            runtime,
            db,
            &run_id,
            CompletionNotice {
                user_id: &user_id,
                bot_id: &bot_id,
                child_conversation_id: &child_id,
                status: status.as_str(),
                output: &output,
                error: validation_error.as_deref(),
            },
        )
        .await;
    }
    hooks::emit(
        db.clone(),
        runtime.config.clone(),
        runtime.registry.executor().clone(),
        hooks::HookEvent {
            user_id: user_id.clone(),
            bot_id: Some(bot_id.clone()),
            scope,
            event: "subagent_stop",
            data: json!({
                "parent_session_id": parent_conversation_id,
                "parent_turn_id": parent_turn_id,
                "child_session_id": child_id,
                "child_subagent_id": run_id,
                "child_goal": goal,
                "child_summary": output.chars().take(2_000).collect::<String>(),
                "child_status": status,
                "duration_ms": started.elapsed().as_millis() as i64,
            }),
        },
    );
    Ok(SubagentResult {
        id: run_id,
        child_conversation_id: child_id,
        status: status.as_str().to_string(),
        output,
        output_json,
        error: validation_error,
        worktree: worktree_json,
    })
}

pub struct CompletionNotice<'a> {
    pub user_id: &'a str,
    pub bot_id: &'a str,
    pub child_conversation_id: &'a str,
    pub status: &'a str,
    pub output: &'a str,
    pub error: Option<&'a str>,
}

async fn notify_completion(
    runtime: &AgentRuntime,
    db: &SqlitePool,
    run_id: &str,
    notice: CompletionNotice<'_>,
) {
    let kind = if notice.status == "completed" {
        "subagent.completed"
    } else {
        "subagent.failed"
    };
    let title = if notice.status == "completed" {
        "Background subagent completed"
    } else {
        "Background subagent stopped"
    };
    let preview: String = notice.output.chars().take(300).collect();
    let mut body = if preview.trim().is_empty() {
        format!("Subagent finished with status {}.", notice.status)
    } else {
        preview
    };
    if let Some(error) = notice.error {
        body = format!("{error}\n\n{body}");
    }
    let payload = json!({
        "run_id": run_id,
        "conversation_id": notice.child_conversation_id,
        "status": notice.status,
        "deep_link": format!("/conversations/{}", notice.child_conversation_id),
    });
    let Ok(Some(notice_row)) = notifications::create_unless_muted(
        db,
        notice.user_id,
        Some(notice.bot_id),
        kind,
        title,
        &body,
        payload.clone(),
    )
    .await
    else {
        return;
    };
    let mut payload = payload;
    payload["notification_id"] = json!(notice_row.id);
    let config = runtime.config.clone();
    let db = db.clone();
    let user_id = notice.user_id.to_string();
    let kind = kind.to_string();
    tokio::spawn(async move {
        push::notify_event_if_allowed(&config, &db, &user_id, &kind, payload).await;
    });
}

pub async fn run_status(
    db: &SqlitePool,
    user_id: &str,
    bot_id: &str,
    run_id: Option<&str>,
) -> Result<Value, sqlx::Error> {
    type Row = (
        String,
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let select = "SELECT id, child_conversation_id, goal, status, created_at, result, finished_at, result_json, error, worktree_json FROM subagent_runs";
    let rows: Vec<Row> = if let Some(run_id) = run_id {
        sqlx::query_as(&format!(
            "{select} WHERE id = ? AND user_id = ? AND bot_id = ? LIMIT 1"
        ))
        .bind(run_id)
        .bind(user_id)
        .bind(bot_id)
        .fetch_all(db)
        .await?
    } else {
        sqlx::query_as(&format!(
            "{select} WHERE user_id = ? AND bot_id = ? ORDER BY created_at DESC LIMIT 10"
        ))
        .bind(user_id)
        .bind(bot_id)
        .fetch_all(db)
        .await?
    };
    let items: Vec<Value> = rows
        .into_iter()
        .map(
            |(
                id,
                child_conversation_id,
                goal,
                status,
                created_at,
                result,
                finished_at,
                result_json,
                error,
                worktree_json,
            )| {
                json!({
                    "id": id,
                    "child_conversation_id": child_conversation_id,
                    "goal": goal,
                    "status": status,
                    "result": result,
                    "result_json": result_json.and_then(|value| serde_json::from_str::<Value>(&value).ok()),
                    "worktree": worktree_json.and_then(|value| serde_json::from_str::<Value>(&value).ok()),
                    "error": error,
                    "created_at": created_at,
                    "finished_at": finished_at,
                })
            },
        )
        .collect();
    if run_id.is_some() {
        Ok(items.into_iter().next().unwrap_or(Value::Null))
    } else {
        Ok(Value::Array(items))
    }
}

pub async fn cancel_run(
    db: &SqlitePool,
    user_id: &str,
    run_id: &str,
) -> Result<Option<SubagentCancelView>, sqlx::Error> {
    let row = crate::db::subagents::find_for_cancel(db, run_id, user_id).await?;
    let Some((id, child_turn_id, status)) = row else {
        return Ok(None);
    };
    if !run_status_is_terminal(&status) {
        crate::db::subagents::cancel_child(db, &child_turn_id, &id).await?;
    }
    crate::db::subagents::cancel_view(db, &id, user_id).await
}
