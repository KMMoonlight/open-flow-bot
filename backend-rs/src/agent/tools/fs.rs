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
        if arguments.get("_wency_effect").is_some() {
            return self
                .context
                .executor
                .checked_change(&context.executor_scope(), "write_file", arguments)
                .await;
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
        if arguments["_wency_effect"].is_object() {
            return self
                .executor()
                .checked_change(&context.executor_scope(), "patch", arguments)
                .await;
        }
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
        if arguments["_wency_effect"].is_object() {
            return self
                .executor()
                .checked_change(&context.executor_scope(), "delete_file", arguments)
                .await;
        }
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
        if arguments.get("_wency_effect").is_some() {
            return self
                .context
                .executor
                .checked_change(&context.executor_scope(), "move_file", arguments)
                .await;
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
        let _admission = crate::services::file_admission::reserve(
            &self.context.db,
            &context.user_id,
            self.context.config.user_storage_quota_bytes,
            &digest,
            data.len(),
        )
        .await
        .map_err(|e| e.to_string())?;
        let existing =
            crate::db::files::find_id_by_digest(&self.context.db, &context.user_id, &digest)
                .await
                .map_err(|error| error.to_string())?;
        let file_id = if let Some(id) = existing {
            id
        } else {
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
            crate::db::files::create(
                &self.context.db,
                &id,
                &context.user_id,
                &digest,
                &name,
                &mime,
                data.len() as i64,
                &stored.to_string_lossy(),
                &now_iso(),
            )
            .await
            .map_err(|error| error.to_string())?;
            id
        };
        let message_seq =
            crate::db::messages::last_assistant_seq_for_turn(&self.context.db, &context.turn_id)
                .await
                .map_err(|error| error.to_string())?;
        if let Some(seq) = message_seq {
            crate::db::files::attach(&self.context.db, seq, &file_id)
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
        let _admission = crate::services::file_admission::reserve(
            &self.context.db,
            &context.user_id,
            self.context.config.user_storage_quota_bytes,
            &digest,
            data.len(),
        )
        .await
        .map_err(|e| e.to_string())?;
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
        crate::db::files::create(
            &self.context.db,
            &file_id,
            &context.user_id,
            &digest,
            name,
            mime,
            data.len() as i64,
            &path.to_string_lossy(),
            &created,
        )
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
