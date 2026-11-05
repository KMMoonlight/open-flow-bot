use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::*;
use super::{ToolCallContext, ToolRegistry};
use crate::agent::types::ImageInput;

impl ToolRegistry {
    pub(super) async fn view_image(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let file_id = arguments
            .get("file_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if file_id.is_some() && path.is_some() {
            return Err("provide either path or file_id, not both".into());
        }
        if let Some(file_id) = file_id {
            let row: Option<(String, String, String, i64)> = sqlx::query_as(
                "SELECT name, mime, path, size FROM files WHERE id = ? AND user_id = ?",
            )
            .bind(file_id)
            .bind(&context.user_id)
            .fetch_optional(&self.context.db)
            .await
            .map_err(|error| error.to_string())?;
            let Some((name, mime, stored_path, size)) = row else {
                return Err("file not found".into());
            };
            if !IMAGE_MIMES.contains(&mime.as_str()) {
                return Err(format!("unsupported image type: {mime}"));
            }
            if size > MAX_VIEW_IMAGE_BYTES as i64 {
                return Err("image is larger than 5MB".into());
            }
            let data = tokio::fs::read(&stored_path)
                .await
                .map_err(|error| format!("read image: {error}"))?;
            if data.len() > MAX_VIEW_IMAGE_BYTES {
                return Err("image is larger than 5MB".into());
            }
            return Ok(json!({
                "file_id": file_id,
                "name": name,
                "mime": mime,
                "size": data.len(),
                "note": "The image is attached to this tool result and visible to you."
            }));
        }
        let Some(path) = path else {
            return Err("path or file_id is required".into());
        };
        let image = self
            .context
            .executor
            .read_image(&context.executor_scope(), path)
            .await?;
        let mime = image
            .get("mime")
            .and_then(Value::as_str)
            .ok_or("executor did not return an image mime type")?;
        if !IMAGE_MIMES.contains(&mime) {
            return Err(format!("unsupported image type: {mime}"));
        }
        let encoded = image
            .get("data_base64")
            .and_then(Value::as_str)
            .ok_or("executor did not return image data")?;
        let data = STANDARD
            .decode(encoded)
            .map_err(|error| format!("invalid image data: {error}"))?;
        if data.len() > MAX_VIEW_IMAGE_BYTES {
            return Err("image is larger than 5MB".into());
        }
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("image")
            .to_string();
        let digest = format!("{:x}", Sha256::digest(&data));
        let existing: Option<(String, String, i64)> = sqlx::query_as(
            "SELECT id, name, size FROM files WHERE user_id = ? AND sha256 = ? LIMIT 1",
        )
        .bind(&context.user_id)
        .bind(&digest)
        .fetch_optional(&self.context.db)
        .await
        .map_err(|error| error.to_string())?;
        let (file_id, name, size) = if let Some((id, existing_name, size)) = existing {
            (id, existing_name, size)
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
            let stored = self.store_file(context, &name, mime, &data).await?;
            let id = stored
                .get("id")
                .and_then(Value::as_str)
                .ok_or("failed to store image")?
                .to_string();
            (id, name, data.len() as i64)
        };
        Ok(json!({
            "file_id": file_id,
            "name": name,
            "mime": mime,
            "size": size,
            "note": "The image is attached to this tool result and visible to you."
        }))
    }

    pub(super) fn sniff_image_mime(data: &[u8]) -> Option<&'static str> {
        if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some("image/png")
        } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
            Some("image/jpeg")
        } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
            Some("image/gif")
        } else if data.len() > 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
            Some("image/webp")
        } else {
            None
        }
    }

    /// Load an image from file_id, workspace path or public URL.
    async fn vision_image(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<(ImageInput, String), String> {
        let raw = |key: &str| {
            arguments
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let file_id = raw("file_id");
        let path = raw("path").or_else(|| raw("image_path"));
        let url = raw("image_url");
        let sources = [file_id.is_some(), path.is_some(), url.is_some()]
            .into_iter()
            .filter(|value| *value)
            .count();
        if sources != 1 {
            return Err("provide exactly one of path, file_id or image_url".into());
        }
        if let Some(file_id) = file_id {
            let row: Option<(String, String, String, i64)> = sqlx::query_as(
                "SELECT name, mime, path, size FROM files WHERE id = ? AND user_id = ?",
            )
            .bind(file_id)
            .bind(&context.user_id)
            .fetch_optional(&self.context.db)
            .await
            .map_err(|error| error.to_string())?;
            let Some((name, mime, stored_path, size)) = row else {
                return Err("file not found".into());
            };
            if !IMAGE_MIMES.contains(&mime.as_str()) {
                return Err(format!("unsupported image type: {mime}"));
            }
            if size > MAX_VIEW_IMAGE_BYTES as i64 {
                return Err("image is larger than 5MB".into());
            }
            let data = tokio::fs::read(&stored_path)
                .await
                .map_err(|error| format!("read image: {error}"))?;
            return Ok((
                ImageInput {
                    mime,
                    data_base64: STANDARD.encode(&data),
                },
                name,
            ));
        }
        if let Some(path) = path {
            let image = self
                .context
                .executor
                .read_image(&context.executor_scope(), path)
                .await?;
            let mime = image
                .get("mime")
                .and_then(Value::as_str)
                .ok_or("executor did not return an image mime type")?
                .to_string();
            if !IMAGE_MIMES.contains(&mime.as_str()) {
                return Err(format!("unsupported image type: {mime}"));
            }
            let encoded = image
                .get("data_base64")
                .and_then(Value::as_str)
                .ok_or("executor did not return image data")?;
            let data = STANDARD
                .decode(encoded)
                .map_err(|error| format!("invalid image data: {error}"))?;
            if data.len() > MAX_VIEW_IMAGE_BYTES {
                return Err("image is larger than 5MB".into());
            }
            let name = std::path::Path::new(path)
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("image")
                .to_string();
            return Ok((image_input(mime, data), name));
        }
        let url = url.unwrap_or_default();
        let (mime, data) = self.fetch_media(url, MAX_VIEW_IMAGE_BYTES, false).await?;
        let name = url
            .rsplit('/')
            .find(|segment| !segment.is_empty())
            .unwrap_or("remote-image")
            .split('?')
            .next()
            .unwrap_or("remote-image")
            .to_string();
        Ok((image_input(mime, data), name))
    }

    pub(super) async fn vision_analyze(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let (image, name) = self.vision_image(arguments, context).await?;
        let prompt = arguments
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("Describe this image in detail. Transcribe visible text, explain charts and note anything unusual.")
            .chars()
            .take(4_000)
            .collect::<String>();
        let (provider, model) = self.tool_model(context).await;
        let analysis = self.analyze_image(context, image, &prompt).await?;
        Ok(json!({
            "analysis": analysis,
            "image": name,
            "provider": provider,
            "model": model,
        }))
    }
}

pub(super) fn image_input(mime: String, data: Vec<u8>) -> ImageInput {
    ImageInput {
        mime,
        data_base64: STANDARD.encode(data),
    }
}
