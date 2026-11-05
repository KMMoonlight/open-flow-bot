use serde_json::{Value, json};

use crate::db::now_iso;
use crate::services::audit;
use crate::services::injection;

use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn goal(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let conversation_id = context.conversation_id.trim();
        if conversation_id.is_empty() {
            return Err("goal requires an active conversation".into());
        }
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "create" => {
                let objective = arguments
                    .get("objective")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("objective is required")?;
                if objective.chars().count() > 4_000 {
                    return Err("objective is too long (max 4000 chars)".into());
                }
                if injection::looks_suspicious(objective) {
                    return Err("goal objective contains injection-like instructions".into());
                }
                let open: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM goals WHERE conversation_id = ? AND status IN ('active', 'paused')",
                )
                .bind(conversation_id)
                .fetch_one(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                if open >= 20 {
                    return Err("too many active goals (max 20); complete or remove some".into());
                }
                let id = uuid::Uuid::new_v4().simple().to_string();
                let now = now_iso();
                sqlx::query(
                    "INSERT INTO goals(id, user_id, bot_id, conversation_id, objective, status, created_at, updated_at) VALUES(?, ?, ?, ?, ?, 'active', ?, ?)",
                )
                .bind(&id)
                .bind(&context.user_id)
                .bind(&context.bot_id)
                .bind(conversation_id)
                .bind(objective)
                .bind(&now)
                .bind(&now)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let _ = audit::record_scoped(
                    &self.context.db,
                    None,
                    Some(&context.user_id),
                    Some(&context.bot_id),
                    "goal.created",
                    Some(&id),
                    json!({"conversation_id": conversation_id}),
                )
                .await;
                Ok(json!({"goal": {
                    "id": id,
                    "objective": objective,
                    "status": "active",
                    "conversation_id": conversation_id,
                }}))
            }
            "list" => {
                let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
                    "SELECT id, objective, status, created_at, updated_at FROM goals WHERE conversation_id = ? AND user_id = ? ORDER BY created_at ASC",
                )
                .bind(conversation_id)
                .bind(&context.user_id)
                .fetch_all(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                Ok(json!({
                    "goals": rows
                        .into_iter()
                        .map(|(id, objective, status, created_at, updated_at)| json!({
                            "id": id,
                            "objective": objective,
                            "status": status,
                            "created_at": created_at,
                            "updated_at": updated_at,
                        }))
                        .collect::<Vec<_>>()
                }))
            }
            "update" => {
                let id = arguments
                    .get("goal_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("goal_id is required")?;
                let objective = arguments
                    .get("objective")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                let status = arguments
                    .get("status")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                if objective.is_none() && status.is_none() {
                    return Err("objective or status is required".into());
                }
                if objective.is_some_and(|value| value.chars().count() > 4_000) {
                    return Err("objective is too long (max 4000 chars)".into());
                }
                if objective.is_some_and(injection::looks_suspicious) {
                    return Err("goal objective contains injection-like instructions".into());
                }
                if let Some(status) = status {
                    if !["active", "paused", "completed", "cancelled"].contains(&status) {
                        return Err("status must be active, paused, completed or cancelled".into());
                    }
                }
                let existing: Option<(String, String)> = sqlx::query_as(
                    "SELECT objective, status FROM goals WHERE id = ? AND conversation_id = ? AND user_id = ?",
                )
                .bind(id)
                .bind(conversation_id)
                .bind(&context.user_id)
                .fetch_optional(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let Some((old_objective, old_status)) = existing else {
                    return Err("goal not found".into());
                };
                let objective = objective.unwrap_or(&old_objective);
                let status = status.unwrap_or(&old_status);
                sqlx::query(
                    "UPDATE goals SET objective = ?, status = ?, updated_at = ? WHERE id = ? AND conversation_id = ? AND user_id = ?",
                )
                .bind(objective)
                .bind(status)
                .bind(now_iso())
                .bind(id)
                .bind(conversation_id)
                .bind(&context.user_id)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let _ = audit::record_scoped(
                    &self.context.db,
                    None,
                    Some(&context.user_id),
                    Some(&context.bot_id),
                    "goal.updated",
                    Some(id),
                    json!({"status": status}),
                )
                .await;
                Ok(json!({"goal": {
                    "id": id,
                    "objective": objective,
                    "status": status,
                    "conversation_id": conversation_id,
                }}))
            }
            "remove" => {
                let id = arguments
                    .get("goal_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("goal_id is required")?;
                let result = sqlx::query(
                    "DELETE FROM goals WHERE id = ? AND conversation_id = ? AND user_id = ?",
                )
                .bind(id)
                .bind(conversation_id)
                .bind(&context.user_id)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                if result.rows_affected() == 0 {
                    return Err("goal not found".into());
                }
                let _ = audit::record_scoped(
                    &self.context.db,
                    None,
                    Some(&context.user_id),
                    Some(&context.bot_id),
                    "goal.deleted",
                    Some(id),
                    json!({"conversation_id": conversation_id}),
                )
                .await;
                Ok(json!({"removed": id}))
            }
            other => Err(format!("unknown goal action: {other}")),
        }
    }
}
