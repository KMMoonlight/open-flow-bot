use std::sync::{Arc, LazyLock};

use serde_json::{Value, json};
use sqlx::SqlitePool;
use thiserror::Error;
use tokio::sync::Mutex;

use crate::agent::runtime::{AgentRuntime, TurnRow};
use crate::db::now_iso;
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

#[derive(Clone, Debug)]
pub struct SubagentResult {
    pub id: String,
    pub child_conversation_id: String,
    pub status: String,
    pub output: String,
    /// Parsed and validated output when the caller supplied a schema.
    pub output_json: Option<Value>,
    /// Why structured output failed validation, when applicable.
    pub error: Option<String>,
    /// Git worktree metadata when the run was isolated.
    pub worktree: Option<Value>,
}

impl SubagentResult {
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

fn is_terminal(status: &str) -> bool {
    ["completed", "failed", "cancelled", "interrupted"].contains(&status)
}

/// Serializes the check-then-insert sequence for subagent runs so parallel
/// tool execution cannot exceed the per-turn run limit.
static CREATE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

/// One entry in a delegated batch. `context` is optional background material
/// appended to the child's goal; `output_schema` constraints are validated
/// before any child starts.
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

/// Delegate a batch concurrently. All tasks are validated before the first
/// child is created so a bad schema cannot leave a partial batch behind.
/// Per-task failures after that point are returned in place.
pub async fn run_tasks(
    runtime: &Arc<AgentRuntime>,
    db: &SqlitePool,
    tasks: &[SubagentTask],
    parent_conversation_id: Option<&str>,
    parent_turn_id: Option<&str>,
    user_id: &str,
    bot_id: &str,
    background: bool,
) -> Result<Vec<Result<SubagentResult, SubagentError>>, SubagentError> {
    if tasks.is_empty() {
        return Err(SubagentError::Invalid("tasks must not be empty".into()));
    }
    if tasks.len() > 10 {
        return Err(SubagentError::Invalid(
            "at most 10 subagent tasks per call".into(),
        ));
    }
    for (index, task) in tasks.iter().enumerate() {
        task.check(index)?;
    }
    let futures = tasks.iter().map(|task| {
        let goal = task.composed_goal();
        let schema = task.output_schema.clone();
        async move {
            if background {
                start_background_subagent(
                    runtime,
                    db,
                    &goal,
                    parent_conversation_id,
                    parent_turn_id,
                    user_id,
                    bot_id,
                    schema.as_ref(),
                )
                .await
            } else {
                run_subagent(
                    runtime,
                    db,
                    &goal,
                    parent_conversation_id,
                    parent_turn_id,
                    user_id,
                    bot_id,
                    schema.as_ref(),
                )
                .await
            }
        }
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

/// Run a subagent and wait for its final answer. Used by the synchronous API
/// endpoint and by the `subagent` tool in foreground mode.
pub async fn run_subagent(
    runtime: &Arc<AgentRuntime>,
    db: &SqlitePool,
    goal: &str,
    parent_conversation_id: Option<&str>,
    parent_turn_id: Option<&str>,
    user_id: &str,
    bot_id: &str,
    output_schema: Option<&Value>,
) -> Result<SubagentResult, SubagentError> {
    let created = create_run(
        runtime,
        db,
        goal,
        parent_conversation_id,
        parent_turn_id,
        user_id,
        bot_id,
        output_schema,
    )
    .await?;
    drive_created(runtime, db, created, true, false).await
}

/// Start a subagent and return its run id immediately. The child turn keeps
/// running (and can still pause for approvals) after the parent tool call and
/// even after the parent turn finishes. A notification is created on finish.
pub async fn start_background_subagent(
    runtime: &Arc<AgentRuntime>,
    db: &SqlitePool,
    goal: &str,
    parent_conversation_id: Option<&str>,
    parent_turn_id: Option<&str>,
    user_id: &str,
    bot_id: &str,
    output_schema: Option<&Value>,
) -> Result<SubagentResult, SubagentError> {
    let created = create_run(
        runtime,
        db,
        goal,
        parent_conversation_id,
        parent_turn_id,
        user_id,
        bot_id,
        output_schema,
    )
    .await?;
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

/// Keep the spawn in a synchronous helper. This breaks the recursive `Send`
/// inference cycle between `run_turn` and the subagent tool.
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
    parent_conversation_id: Option<&str>,
    parent_turn_id: Option<&str>,
    user_id: &str,
    bot_id: &str,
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
    let depth: i64 = if let Some(parent_turn_id) = parent_turn_id {
        let parent: Option<i64> = sqlx::query_scalar(
            "SELECT depth FROM subagent_runs WHERE child_turn_id = ? ORDER BY created_at DESC LIMIT 1",
        )
        .bind(parent_turn_id)
        .fetch_optional(db)
        .await?;
        parent.unwrap_or(0) + 1
    } else {
        0
    };
    if depth > runtime.config.max_subagent_depth as i64 {
        return Err(SubagentError::Invalid(format!(
            "subagent depth limit exceeded ({depth}/{})",
            runtime.config.max_subagent_depth
        )));
    }
    if let Some(parent_turn_id) = parent_turn_id {
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM subagent_runs WHERE parent_turn_id = ?")
                .bind(parent_turn_id)
                .fetch_one(db)
                .await?;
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
    // A child agent cannot ask the user anything its parent could not ask.
    // Propagate the parent's origin so a subagent started by a job/webhook is
    // also treated as unattended.
    let origin: String = if let Some(parent_turn_id) = parent_turn_id {
        sqlx::query_scalar("SELECT origin FROM turns WHERE id = ?")
            .bind(parent_turn_id)
            .fetch_optional(db)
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
    sqlx::query(
        "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?)",
    )
    .bind(&child_id)
    .bind(user_id)
    .bind(bot_id)
    .bind(format!("Subagent · {title}"))
    .bind(&created)
    .bind(&created)
    .execute(db)
    .await?;
    sqlx::query(
        "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, client_msg_id, origin, created_at) VALUES(?, ?, ?, ?, 'queued', ?, ?, ?)",
    )
    .bind(&turn_id)
    .bind(&child_id)
    .bind(user_id)
    .bind(bot_id)
    .bind(format!("subagent:{turn_id}"))
    .bind(&origin)
    .bind(&created)
    .execute(db)
    .await?;
    let turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(db)
        .await?;
    // Register the run before the child starts so clients can cancel a
    // long-running subagent while it is still working or waiting for an
    // approval.
    sqlx::query(
        "INSERT INTO subagent_runs(id, user_id, bot_id, parent_conversation_id, child_conversation_id, child_turn_id, parent_turn_id, depth, goal, status, result, output_schema, created_at, finished_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, 'running', NULL, ?, ?, NULL)",
    )
    .bind(&run_id)
    .bind(user_id)
    .bind(bot_id)
    .bind(parent_conversation_id.unwrap_or(&child_id))
    .bind(&child_id)
    .bind(&turn_id)
    .bind(parent_turn_id)
    .bind(depth)
    .bind(goal)
    .bind(output_schema.as_ref().map(|schema| schema.to_string()))
    .bind(&created)
    .execute(db)
    .await?;
    drop(create_guard);
    let worktree = if runtime.config.subagent_worktree_isolation && depth == 0 {
        create_worktree(runtime, db, &run_id, &turn_id, user_id).await
    } else {
        None
    };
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
    Ok(CreatedRun {
        run_id,
        child_conversation_id: child_id,
        child_turn_id: turn_id,
        parent_turn_id: parent_turn_id.map(str::to_string),
        parent_conversation_id: parent_conversation_id.map(str::to_string),
        user_id: user_id.to_string(),
        bot_id: bot_id.to_string(),
        goal: goal.to_string(),
        output_schema,
        worktree,
    })
}

/// Create a git worktree for a top-level subagent and point its child turn at
/// it. Any failure (not a git repository, missing git, executor down) is a
/// soft fallback to the shared workspace, matching Hermes' behavior.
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
            tracing::info!(%error, "subagent worktree unavailable; using shared workspace");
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
    let turn_update = sqlx::query("UPDATE turns SET workspace_subdir = ? WHERE id = ?")
        .bind(&path)
        .bind(turn_id)
        .execute(db)
        .await;
    let run_update = sqlx::query(
        "UPDATE subagent_runs SET worktree_path = ?, worktree_branch = ?, worktree_base = ? WHERE id = ?",
    )
    .bind(&path)
    .bind(&branch)
    .bind(&base)
    .bind(run_id)
    .execute(db)
    .await;
    if let Err(error) = turn_update.and(run_update) {
        tracing::warn!(%error, "failed to persist subagent worktree; using shared workspace");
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
        user_id.clone(),
        Some(bot_id.clone()),
        scope.clone(),
        "subagent_start",
        json!({
            "parent_session_id": parent_conversation_id,
            "parent_turn_id": parent_turn_id,
            "child_session_id": child_id,
            "child_subagent_id": run_id,
            "child_goal": goal,
        }),
    );
    let run_result = Box::pin(runtime.run_turn(&turn_id)).await;
    let mut final_turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(db)
        .await?;
    let mut status = if run_result.is_ok() {
        final_turn.status.clone()
    } else {
        "failed".to_string()
    };
    // If the runtime failed before transitioning the turn, mark it failed
    // immediately instead of polling a turn nobody will finish.
    if run_result.is_err() && !is_terminal(&status) {
        let _ = sqlx::query(
            "UPDATE turns SET status = 'failed', error = COALESCE(error, 'subagent runtime error'), finished_at = ? WHERE id = ? AND status IN ('queued','running')",
        )
        .bind(now_iso())
        .bind(&turn_id)
        .execute(db)
        .await;
        status = "failed".into();
    }

    // A child turn that needs approval suspends itself. Keep the parent tool
    // call alive until the approval is decided and the child finishes, so the
    // child's answer is returned to the parent instead of being dropped.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(35 * 60);
    while !is_terminal(&status) {
        if std::time::Instant::now() >= deadline {
            cancel_child(db, &turn_id, &run_id).await?;
            status = "cancelled".into();
            break;
        }
        let run_state: Option<(String,)> =
            sqlx::query_as("SELECT status FROM subagent_runs WHERE id = ?")
                .bind(&run_id)
                .fetch_optional(db)
                .await?;
        if run_state.as_ref().map(|(value,)| value.as_str()) == Some("cancelled") {
            cancel_child(db, &turn_id, &run_id).await?;
            status = "cancelled".into();
            break;
        }
        if watch_parent {
            if let Some(parent_turn_id) = parent_turn_id.as_deref() {
                let parent_cancelled: Option<i64> =
                    sqlx::query_scalar("SELECT cancel_requested FROM turns WHERE id = ?")
                        .bind(parent_turn_id)
                        .fetch_optional(db)
                        .await?;
                if parent_cancelled.unwrap_or(0) != 0 {
                    cancel_child(db, &turn_id, &run_id).await?;
                    status = "cancelled".into();
                    break;
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        final_turn = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
            .bind(&turn_id)
            .fetch_one(db)
            .await?;
        status = final_turn.status.clone();
    }

    if run_result.is_err() && !is_terminal(&status) {
        let _ = sqlx::query(
            "UPDATE turns SET status = 'failed', error = COALESCE(error, 'subagent runtime error'), finished_at = ? WHERE id = ? AND status IN ('queued','running')",
        )
        .bind(now_iso())
        .bind(&turn_id)
        .execute(db)
        .await;
        status = "failed".into();
    }

    let output: Option<String> = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'assistant' ORDER BY seq DESC LIMIT 1",
    )
    .bind(&child_id)
    .fetch_optional(db)
    .await?;
    let output = output.unwrap_or_default();
    let mut output_json = None;
    let mut validation_error = None;
    if let (Some(schema), "completed") = (output_schema.as_ref(), status.as_str()) {
        match json_schema::extract_json(&output)
            .and_then(|value| json_schema::validate(schema, &value).map(|()| value))
        {
            Ok(value) => output_json = Some(value),
            Err(message) => {
                status = "failed".into();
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
                    "dirty": value.get("dirty").cloned().unwrap_or_else(|| json!(false)),
                }),
                Err(error) => {
                    tracing::warn!(%error, "failed to read subagent worktree status");
                    worktree.to_json()
                }
            },
        ),
        None => None,
    };
    sqlx::query(
        "UPDATE subagent_runs SET status = ?, result = ?, result_json = ?, error = ?, finished_at = ?, worktree_json = ? WHERE id = ?",
    )
    .bind(&status)
    .bind(&output)
    .bind(output_json.as_ref().map(|value| value.to_string()))
    .bind(&validation_error)
    .bind(now_iso())
    .bind(worktree_json.as_ref().map(|value| value.to_string()))
    .bind(&run_id)
    .execute(db)
    .await?;
    if notify {
        notify_completion(
            runtime,
            db,
            &run_id,
            &user_id,
            &bot_id,
            &child_id,
            &status,
            &output,
            validation_error.as_deref(),
        )
        .await;
    }
    hooks::emit(
        db.clone(),
        runtime.config.clone(),
        runtime.registry.executor().clone(),
        user_id.clone(),
        Some(bot_id.clone()),
        scope,
        "subagent_stop",
        json!({
            "parent_session_id": parent_conversation_id,
            "parent_turn_id": parent_turn_id,
            "child_session_id": child_id,
            "child_subagent_id": run_id,
            "child_goal": goal,
            "child_summary": output.chars().take(2_000).collect::<String>(),
            "child_status": status,
            "duration_ms": started.elapsed().as_millis() as i64,
        }),
    );
    Ok(SubagentResult {
        id: run_id,
        child_conversation_id: child_id,
        status,
        output,
        output_json,
        error: validation_error,
        worktree: worktree_json,
    })
}

async fn notify_completion(
    runtime: &AgentRuntime,
    db: &SqlitePool,
    run_id: &str,
    user_id: &str,
    bot_id: &str,
    child_conversation_id: &str,
    status: &str,
    output: &str,
    error: Option<&str>,
) {
    let kind = if status == "completed" {
        "subagent.completed"
    } else {
        "subagent.failed"
    };
    let title = if status == "completed" {
        "Background subagent completed"
    } else {
        "Background subagent stopped"
    };
    let preview: String = output.chars().take(300).collect();
    let mut body = if preview.trim().is_empty() {
        format!("Subagent finished with status {status}.")
    } else {
        preview
    };
    if let Some(error) = error {
        body = format!("{error}\n\n{body}");
    }
    let payload = json!({
        "run_id": run_id,
        "conversation_id": child_conversation_id,
        "status": status,
        "deep_link": format!("agent://conversation/{child_conversation_id}"),
    });
    let _ = notifications::create_unless_muted(
        db,
        user_id,
        Some(bot_id),
        kind,
        title,
        &body,
        payload.clone(),
    )
    .await;
    let config = runtime.config.clone();
    let db = db.clone();
    let user_id = user_id.to_string();
    let kind = kind.to_string();
    tokio::spawn(async move {
        push::notify_event_if_allowed(&config, &db, &user_id, &kind, payload).await;
    });
}

/// Status of one run, or the most recent runs for this user and bot.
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

async fn cancel_child(db: &SqlitePool, turn_id: &str, run_id: &str) -> Result<(), sqlx::Error> {
    let now = now_iso();
    sqlx::query(
        "UPDATE turns SET cancel_requested = 1, status = 'cancelled', finished_at = ? WHERE id = ? AND status IN ('queued','running','waiting_approval')",
    )
    .bind(&now)
    .bind(turn_id)
    .execute(db)
    .await?;
    sqlx::query(
        "UPDATE approvals SET status = 'cancelled' WHERE turn_id = ? AND status = 'pending'",
    )
    .bind(turn_id)
    .execute(db)
    .await?;
    sqlx::query(
        "UPDATE subagent_runs SET status = 'cancelled', finished_at = ? WHERE id = ? AND status NOT IN ('completed','failed','cancelled','interrupted')",
    )
    .bind(&now)
    .bind(run_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn cancel_run(
    db: &SqlitePool,
    user_id: &str,
    run_id: &str,
) -> Result<Option<Value>, sqlx::Error> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT id, child_turn_id, status FROM subagent_runs WHERE id = ? AND user_id = ?",
    )
    .bind(run_id)
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    let Some((id, child_turn_id, status)) = row else {
        return Ok(None);
    };
    if !is_terminal(&status) {
        cancel_child(db, &child_turn_id, &id).await?;
    }
    let row: Option<(
        String,
        String,
        String,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT id, child_conversation_id, goal, result, status, finished_at, result_json, error, worktree_json FROM subagent_runs WHERE id = ? AND user_id = ?",
    )
    .bind(&id)
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(
        |(
            id,
            child_conversation_id,
            goal,
            result,
            status,
            finished_at,
            result_json,
            error,
            worktree_json,
        )| {
            json!({
                "id": id,
                "child_conversation_id": child_conversation_id,
                "goal": goal,
                "result": result,
                "result_json": result_json.and_then(|value| serde_json::from_str::<Value>(&value).ok()),
                "worktree": worktree_json.and_then(|value| serde_json::from_str::<Value>(&value).ok()),
                "error": error,
                "status": status,
                "finished_at": finished_at,
            })
        },
    ))
}
