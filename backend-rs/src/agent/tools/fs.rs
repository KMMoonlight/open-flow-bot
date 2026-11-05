use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::db::now_iso;
use crate::services::documents;

use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn read_file(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if path.is_empty() {
            return Err("path is required".into());
        }
        let offset = arguments.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let limit = arguments
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20_000)
            .clamp(1, 100_000) as usize;
        self.context
            .executor
            .read(&context.executor_scope(), path, offset, limit)
            .await
    }

    pub(super) async fn write_file(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let content = arguments
            .get("content")
            .and_then(Value::as_str)
            .ok_or("path and content are required")?;
        if path.is_empty() {
            return Err("path is required".into());
        }
        if content.len() > 500_000 {
            return Err("content is too large (max 500000 chars)".into());
        }
        self.context
            .executor
            .write(&context.executor_scope(), path, content)
            .await
    }

    pub(super) async fn patch(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let old = arguments
            .get("old")
            .and_then(Value::as_str)
            .ok_or("path, old and new are required")?;
        let new = arguments
            .get("new")
            .and_then(Value::as_str)
            .ok_or("path, old and new are required")?;
        if path.is_empty() {
            return Err("path is required".into());
        }
        self.context
            .executor
            .patch(&context.executor_scope(), path, old, new)
            .await
    }

    pub(super) async fn delete_file(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if path.is_empty() {
            return Err("path is required".into());
        }
        self.context
            .executor
            .delete(&context.executor_scope(), path)
            .await
    }

    pub(super) async fn move_file(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let from = arguments
            .get("from")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let to = arguments
            .get("to")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if from.is_empty() || to.is_empty() {
            return Err("from and to are required".into());
        }
        self.context
            .executor
            .rename(&context.executor_scope(), from, to)
            .await
    }

    pub(super) async fn make_dir(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if path.is_empty() {
            return Err("path is required".into());
        }
        self.context
            .executor
            .make_dir(&context.executor_scope(), path)
            .await
    }

    pub(super) async fn list_dir(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments.get("path").and_then(Value::as_str).unwrap_or(".");
        self.context
            .executor
            .list(&context.executor_scope(), path)
            .await
    }

    pub(super) async fn send_file(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if path.is_empty() {
            return Err("path is required".into());
        }
        let exported = self
            .context
            .executor
            .export(&context.executor_scope(), path)
            .await?;
        let source = exported
            .get("path")
            .and_then(Value::as_str)
            .ok_or("executor did not return an exported path")?;
        let name = exported
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("artifact.bin")
            .to_string();
        let data = tokio::fs::read(source)
            .await
            .map_err(|error| format!("read exported file: {error}"))?;
        if data.len() > 50 * 1024 * 1024 {
            return Err("file is larger than 50MB".into());
        }
        let digest = format!("{:x}", Sha256::digest(&data));
        let existing: Option<(String,)> =
            sqlx::query_as("SELECT id FROM files WHERE user_id = ? AND sha256 = ? LIMIT 1")
                .bind(&context.user_id)
                .bind(&digest)
                .fetch_optional(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
        let file_id = if let Some((id,)) = existing {
            id
        } else {
            let quota = self.context.config.user_storage_quota_bytes;
            if quota > 0 {
                let used: i64 = sqlx::query_scalar(
                    "SELECT COALESCE(SUM(size), 0) FROM (SELECT DISTINCT sha256, size FROM files WHERE user_id = ?)",
                )
                .bind(&context.user_id)
                .fetch_one(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                if used + data.len() as i64 > quota {
                    return Err(format!(
                        "user storage quota exceeded ({used}/{quota} bytes)"
                    ));
                }
            }
            let files_dir = self.context.config.files_dir_for_user(&context.user_id);
            tokio::fs::create_dir_all(&files_dir)
                .await
                .map_err(|error| error.to_string())?;
            let stored = files_dir.join(&digest);
            if !stored.exists() {
                tokio::fs::write(&stored, &data)
                    .await
                    .map_err(|error| error.to_string())?;
            }
            let mime = mime_guess::from_path(&name)
                .first_or_octet_stream()
                .to_string();
            let text_path = documents::text_path_for(&stored.to_string_lossy());
            let extract_name = name.clone();
            let extract_mime = mime.clone();
            let extract_data = data.clone();
            if let Ok(Some(document)) = tokio::task::spawn_blocking(move || {
                documents::extract(&extract_name, &extract_mime, &extract_data)
            })
            .await
            {
                let _ = tokio::fs::write(&text_path, document.text).await;
            }
            let id = uuid::Uuid::new_v4().simple().to_string();
            sqlx::query(
                "INSERT INTO files(id, user_id, sha256, name, mime, size, path, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(&context.user_id)
            .bind(&digest)
            .bind(&name)
            .bind(&mime)
            .bind(data.len() as i64)
            .bind(stored.to_string_lossy().to_string())
            .bind(now_iso())
            .execute(&self.context.db)
            .await
            .map_err(|error| error.to_string())?;
            id
        };
        let message_seq =
            crate::db::messages::last_assistant_seq_for_turn(&self.context.db, &context.turn_id)
                .await
                .map_err(|error| error.to_string())?;
        if let Some(seq) = message_seq {
            sqlx::query(
                "INSERT OR IGNORE INTO message_attachments(message_seq, file_id) VALUES(?, ?)",
            )
            .bind(seq)
            .bind(&file_id)
            .execute(&self.context.db)
            .await
            .map_err(|error| error.to_string())?;
        }
        Ok(json!({
            "file_id": file_id,
            "name": name,
            "size": data.len(),
            "attached": message_seq.is_some(),
        }))
    }

    pub(super) async fn store_file(
        &self,
        context: &ToolCallContext,
        name: &str,
        mime: &str,
        data: &[u8],
    ) -> Result<Value, String> {
        let digest = format!("{:x}", Sha256::digest(data));
        let dir = self.context.config.files_dir_for_user(&context.user_id);
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|error| error.to_string())?;
        let path = dir.join(&digest);
        if !path.exists() {
            tokio::fs::write(&path, data)
                .await
                .map_err(|error| error.to_string())?;
        }
        let file_id = uuid::Uuid::new_v4().simple().to_string();
        let created = crate::db::now_iso();
        sqlx::query(
            "INSERT INTO files(id, user_id, sha256, name, mime, size, path, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&file_id)
        .bind(&context.user_id)
        .bind(&digest)
        .bind(name)
        .bind(mime)
        .bind(data.len() as i64)
        .bind(path.to_string_lossy().to_string())
        .bind(&created)
        .execute(&self.context.db)
        .await
        .map_err(|error| error.to_string())?;
        let url = format!("/v1/files/{file_id}");
        Ok(json!({
            "id": file_id,
            "name": name,
            "mime": mime,
            "size": data.len(),
            "sha256": digest,
            "created_at": created,
            "url": url,
        }))
    }
}
