use std::sync::Arc;

use serde_json::{Value, json};
use sqlx::SqlitePool;
use thiserror::Error;

use crate::agent::runtime::{AgentRuntime, TurnRow};
use crate::db::now_iso;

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
}

impl SubagentResult {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "child_conversation_id": self.child_conversation_id,
            "status": self.status,
            "output": self.output,
        })
    }
}

pub async fn run_subagent(
    runtime: &Arc<AgentRuntime>,
    db: &SqlitePool,
    goal: &str,
    parent_conversation_id: Option<&str>,
) -> Result<SubagentResult, SubagentError> {
    let goal = goal.trim();
    if goal.is_empty() {
        return Err(SubagentError::Invalid("goal is required".into()));
    }
    if goal.chars().count() > 20_000 {
        return Err(SubagentError::Invalid("goal is too long".into()));
    }
    let child_id = uuid::Uuid::new_v4().simple().to_string();
    let turn_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    let title: String = goal
        .lines()
        .next()
        .unwrap_or("subagent")
        .chars()
        .take(80)
        .collect();
    sqlx::query("INSERT INTO conversations(id, title, created_at, updated_at) VALUES(?, ?, ?, ?)")
        .bind(&child_id)
        .bind(format!("Subagent · {title}"))
        .bind(&created)
        .bind(&created)
        .execute(db)
        .await?;
    sqlx::query(
        "INSERT INTO turns(id, conversation_id, status, client_msg_id, created_at) VALUES(?, ?, 'queued', ?, ?)",
    )
    .bind(&turn_id)
    .bind(&child_id)
    .bind(format!("subagent:{turn_id}"))
    .bind(&created)
    .execute(db)
    .await?;
    let turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(db)
        .await?;
    runtime
        .append_user_message(&turn, goal)
        .await
        .map_err(|error| SubagentError::Runtime(error.to_string()))?;
    let run_result = Box::pin(runtime.run_turn(&turn_id)).await;
    let final_turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(db)
        .await?;
    let output: Option<String> = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'assistant' ORDER BY seq DESC LIMIT 1",
    )
    .bind(&child_id)
    .fetch_optional(db)
    .await?;
    let status = if run_result.is_ok() {
        final_turn.status.clone()
    } else {
        "failed".to_string()
    };
    let output = output.unwrap_or_default();
    let run_id = uuid::Uuid::new_v4().simple().to_string();
    sqlx::query(
        "INSERT INTO subagent_runs(id, parent_conversation_id, child_conversation_id, goal, status, result, created_at, finished_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&run_id)
    .bind(parent_conversation_id.unwrap_or(&child_id))
    .bind(&child_id)
    .bind(goal)
    .bind(&status)
    .bind(&output)
    .bind(&created)
    .bind(now_iso())
    .execute(db)
    .await?;
    Ok(SubagentResult {
        id: run_id,
        child_conversation_id: child_id,
        status,
        output,
    })
}
