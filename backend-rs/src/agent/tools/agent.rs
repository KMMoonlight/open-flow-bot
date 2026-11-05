use serde_json::{Value, json};

use crate::db::now_iso;
use crate::services::memories::MemoryService;

use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn todo(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let conversation_id = context.conversation_id.trim();
        if conversation_id.is_empty() {
            return Err("todo requires an active conversation".into());
        }
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "add" => {
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("content is required")?;
                if content.chars().count() > 500 {
                    return Err("todo content is too long (max 500 chars)".into());
                }
                let count: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM todos WHERE conversation_id = ? AND status != 'completed'",
                )
                .bind(conversation_id)
                .fetch_one(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                if count >= 100 {
                    return Err("too many open todos (max 100); complete or remove some".into());
                }
                let id = uuid::Uuid::new_v4().simple().to_string();
                let now = now_iso();
                sqlx::query(
                    "INSERT INTO todos(id, conversation_id, user_id, bot_id, content, status, created_at, updated_at) VALUES(?, ?, ?, ?, ?, 'pending', ?, ?)",
                )
                .bind(&id)
                .bind(conversation_id)
                .bind(&context.user_id)
                .bind(&context.bot_id)
                .bind(content)
                .bind(&now)
                .bind(&now)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                Ok(json!({"todo": {"id": id, "content": content, "status": "pending"}}))
            }
            "list" => {
                let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
                    "SELECT id, content, status, created_at, updated_at FROM todos WHERE conversation_id = ? ORDER BY CASE status WHEN 'in_progress' THEN 0 WHEN 'pending' THEN 1 ELSE 2 END, created_at",
                )
                .bind(conversation_id)
                .fetch_all(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let todos: Vec<Value> = rows
                    .into_iter()
                    .map(|(id, content, status, created_at, updated_at)| {
                        json!({
                            "id": id,
                            "content": content,
                            "status": status,
                            "created_at": created_at,
                            "updated_at": updated_at,
                        })
                    })
                    .collect();
                Ok(json!({"todos": todos}))
            }
            "update" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                let status = arguments
                    .get("status")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                if content.is_none() && status.is_none() {
                    return Err("content or status is required".into());
                }
                if let Some(status) = status {
                    if !["pending", "in_progress", "completed"].contains(&status) {
                        return Err("status must be pending, in_progress or completed".into());
                    }
                }
                let existing: Option<(String, String)> = sqlx::query_as(
                    "SELECT content, status FROM todos WHERE id = ? AND conversation_id = ?",
                )
                .bind(id)
                .bind(conversation_id)
                .fetch_optional(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let Some((old_content, old_status)) = existing else {
                    return Err("todo not found".into());
                };
                let content = content.unwrap_or(&old_content);
                let status = status.unwrap_or(&old_status);
                sqlx::query(
                    "UPDATE todos SET content = ?, status = ?, updated_at = ? WHERE id = ? AND conversation_id = ?",
                )
                .bind(content)
                .bind(status)
                .bind(now_iso())
                .bind(id)
                .bind(conversation_id)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                Ok(json!({"todo": {"id": id, "content": content, "status": status}}))
            }
            "remove" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                let result = sqlx::query("DELETE FROM todos WHERE id = ? AND conversation_id = ?")
                    .bind(id)
                    .bind(conversation_id)
                    .execute(&self.context.db)
                    .await
                    .map_err(|error| error.to_string())?;
                if result.rows_affected() == 0 {
                    return Err("todo not found".into());
                }
                Ok(json!({"removed": id}))
            }
            "clear" => {
                let result = sqlx::query("DELETE FROM todos WHERE conversation_id = ?")
                    .bind(conversation_id)
                    .execute(&self.context.db)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(json!({"removed": result.rows_affected()}))
            }
            other => Err(format!("unknown todo action: {other}")),
        }
    }

    pub(super) async fn memory(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let memories = MemoryService::new(self.context.db.clone(), self.context.config.clone());
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "add" => {
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let added = memories
                    .add(
                        &context.user_id,
                        &context.bot_id,
                        content,
                        "manual",
                        Some(&context.conversation_id),
                    )
                    .await?;
                Ok(json!({
                    "added": added.get("content").cloned().unwrap_or_else(|| json!(content.trim())),
                    "memory": added
                }))
            }
            "list" => Ok(json!({
                "entries": memories
                    .list(&context.user_id, &context.bot_id, 100)
                    .await?
                    .into_iter()
                    .map(|row| row.content)
                    .collect::<Vec<_>>(),
            })),
            "patch" => {
                let substring = arguments
                    .get("substring")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                match memories
                    .patch(&context.user_id, &context.bot_id, substring, content)
                    .await?
                {
                    Some(memory) => Ok(json!({"patched": true, "memory": memory})),
                    None => Err(format!("no memory matched: {substring}")),
                }
            }
            "remove" => {
                let substring = arguments
                    .get("substring")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let removed = memories
                    .remove(&context.user_id, &context.bot_id, substring)
                    .await?;
                Ok(json!({"removed": removed}))
            }
            _ => Err("action must be add, list, patch or remove".into()),
        }
    }
}
