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
                let count = crate::db::todos::count_open(&self.context.db, conversation_id)
                    .await
                    .map_err(|error| error.to_string())?;
                if count >= 100 {
                    return Err("too many open todos (max 100); complete or remove some".into());
                }
                let id = uuid::Uuid::new_v4().simple().to_string();
                let now = now_iso();
                crate::db::todos::create(
                    &self.context.db,
                    &id,
                    conversation_id,
                    &context.user_id,
                    &context.bot_id,
                    content,
                    &now,
                )
                .await
                .map_err(|error| error.to_string())?;
                Ok(json!({"todo": {"id": id, "content": content, "status": "pending"}}))
            }
            "list" => {
                let rows =
                    crate::db::todos::list_for_conversation(&self.context.db, conversation_id)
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
                if let Some(status) = status
                    && !["pending", "in_progress", "completed"].contains(&status)
                {
                    return Err("status must be pending, in_progress or completed".into());
                }
                let existing =
                    crate::db::todos::content_and_status(&self.context.db, id, conversation_id)
                        .await
                        .map_err(|error| error.to_string())?;
                let Some((old_content, old_status)) = existing else {
                    return Err("todo not found".into());
                };
                let content = content.unwrap_or(&old_content);
                let status = status.unwrap_or(&old_status);
                crate::db::todos::update(
                    &self.context.db,
                    id,
                    conversation_id,
                    content,
                    status,
                    &now_iso(),
                )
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
                let removed = crate::db::todos::delete(&self.context.db, id, conversation_id)
                    .await
                    .map_err(|error| error.to_string())?;
                if !removed {
                    return Err("todo not found".into());
                }
                Ok(json!({"removed": id}))
            }
            "clear" => {
                let mut tx = self
                    .context
                    .db
                    .begin_with("BEGIN IMMEDIATE")
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(expected) = arguments.get("_wency_effect") {
                    let rows = crate::db::todos::list_for_conversation(&mut *tx, conversation_id)
                        .await
                        .map_err(|e| e.to_string())?;
                    if super::effects::todo_effect(&rows) != *expected {
                        return Err("待办已变更，请重新核对。".into());
                    }
                }
                let removed = crate::db::todos::clear(&mut *tx, conversation_id)
                    .await
                    .map_err(|error| error.to_string())?;
                tx.commit().await.map_err(|e| e.to_string())?;
                Ok(json!({"removed": removed}))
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
        let learning = matches!(action, "add" | "patch")
            && !context.turn_id.is_empty()
            && crate::db::turns::get_for_user(&self.context.db, &context.turn_id, &context.user_id)
                .await
                .map_err(|e| e.to_string())?
                .is_some_and(|t| t.origin == "interactive");
        if learning
            && !crate::services::memories::learnable(
                arguments["content"].as_str().unwrap_or_default(),
            )
        {
            return Err("请用 320 字以内概括长期有效的偏好或事实".into());
        }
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
                        if learning { "auto" } else { "manual" },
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
                if memories
                    .controlled(&context.user_id)
                    .await
                    .map_err(|e| e.to_string())?
                {
                    return memories
                        .propose_patch(
                            &context.user_id,
                            &context.bot_id,
                            substring,
                            content,
                            &context.conversation_id,
                        )
                        .await;
                }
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
                    .remove_checked(
                        &context.user_id,
                        &context.bot_id,
                        substring,
                        arguments.get("_wency_effect"),
                    )
                    .await?;
                Ok(json!({"removed": removed}))
            }
            _ => Err("action must be add, list, patch or remove".into()),
        }
    }
}
