use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::*;
use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn video_generate(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let prompt = arguments
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or("prompt is required")?;
        if prompt.chars().count() > 4_000 {
            return Err("prompt is too large (max 4000 chars)".into());
        }
        let operation = arguments
            .get("operation")
            .and_then(Value::as_str)
            .unwrap_or("generate");
        if !["generate", "edit", "extend"].contains(&operation) {
            return Err("operation must be generate, edit or extend".into());
        }
        let video_url = arguments
            .get("video_url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if operation != "generate" && video_url.is_none() {
            return Err("video_url is required for edit or extend".into());
        }
        let image_url = arguments.get("image_url").and_then(Value::as_str);
        let use_xai = match self.context.config.video_provider.as_str() {
            "xai" => true,
            "generic" => false,
            _ => {
                self.context.config.xai_api_key.is_some()
                    && self.context.config.video_generation_url.is_none()
            }
        };
        if !use_xai && let Ok(id)=crate::agent::turn::execute::REQUEST_ID.try_with(Clone::clone) &&
            sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM tool_runs WHERE request_id=? AND turn_id=? AND remote_job IS NOT NULL)").bind(id).bind(&context.turn_id).fetch_one(&self.context.db).await.map_err(|e|e.to_string())?{
            return Err("视频服务配置已更改，请恢复原服务后核对已有任务。".into())
        }
        if use_xai {
            return self
                .video_generate_xai(prompt, operation, video_url, image_url, context)
                .await;
        }
        if operation != "generate" {
            return Err(
                "video edit/extend requires the xAI provider; set VIDEO_PROVIDER=xai and XAI_API_KEY"
                    .into(),
            );
        }
        let Some(endpoint) = self.context.config.video_generation_url.clone() else {
            return Err(
                "video_generate is not configured; set VIDEO_GENERATION_URL, or XAI_API_KEY with VIDEO_PROVIDER=xai".into(),
            );
        };
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|error| error.to_string())?;
        let mut request = client.post(&endpoint).json(&json!({
            "model": self.context.config.video_generation_model,
            "prompt": prompt,
            "image_url": image_url,
        }));
        if let Ok(key) = crate::agent::turn::execute::REQUEST_ID.try_with(Clone::clone) {
            request = request.header("Idempotency-Key", key);
        }
        if let Some(key) = self.context.config.video_generation_api_key.as_deref() {
            request = request.bearer_auth(key);
        }
        let response = request.send().await.map_err(|error| error.to_string())?;
        let status = response.status();
        let payload: Value = response.json().await.map_err(|error| error.to_string())?;
        if !status.is_success() {
            return Err(format!("video API returned {status}: {payload}"));
        }
        let mime = payload
            .get("mime")
            .and_then(Value::as_str)
            .unwrap_or("video/mp4")
            .to_string();
        if !mime.starts_with("video/") {
            return Err(format!("video API returned unsupported mime: {mime}"));
        }
        let data = if let Some(encoded) = payload.get("data_base64").and_then(Value::as_str) {
            STANDARD
                .decode(encoded)
                .map_err(|error| format!("invalid video data: {error}"))?
        } else if let Some(url) = payload.get("url").and_then(Value::as_str) {
            self.fetch_media(url, 128 * 1024 * 1024, true).await?.1
        } else {
            return Err("video API returned neither url nor data_base64".into());
        };
        let extension = match mime.as_str() {
            "video/webm" => "webm",
            "video/quicktime" => "mov",
            _ => "mp4",
        };
        let name = format!("generated-{}.{}", uuid::Uuid::new_v4().simple(), extension);
        let file = self.store_file(context, &name, &mime, &data).await?;
        Ok(json!({
            "file": file,
            "prompt": prompt,
            "provider": "generic",
            "model": self.context.config.video_generation_model,
        }))
    }

    async fn video_generate_xai(
        &self,
        prompt: &str,
        operation: &str,
        video_url: Option<&str>,
        image_url: Option<&str>,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let key = self
            .context
            .config
            .xai_api_key
            .as_deref()
            .filter(|key| !key.trim().is_empty())
            .ok_or("video provider 'xai' requires XAI_API_KEY")?;
        for url in [video_url, image_url].into_iter().flatten() {
            let parsed =
                reqwest::Url::parse(url).map_err(|error| format!("invalid media URL: {error}"))?;
            ensure_public_url(
                &parsed,
                self.context.config.allow_private_urls,
                &self.context.config.web_blocklist,
            )
            .await?;
        }
        let base = self.context.config.xai_base_url.trim_end_matches('/');
        let path = match operation {
            "edit" => "/videos/edits",
            "extend" => "/videos/extensions",
            _ => "/videos/generations",
        };
        let mut body = json!({
            "model": self.context.config.xai_video_model,
            "prompt": prompt,
        });
        if let Some(url) = image_url {
            body["image_url"] = json!(url);
        }
        if let Some(url) = video_url {
            body["video_url"] = json!(url);
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|error| error.to_string())?;
        let local = crate::agent::turn::execute::REQUEST_ID
            .try_with(Clone::clone)
            .ok();
        let saved: Option<String> =
            sqlx::query_scalar("SELECT remote_job FROM tool_runs WHERE request_id=? AND turn_id=?")
                .bind(&local)
                .bind(&context.turn_id)
                .fetch_optional(&self.context.db)
                .await
                .map_err(|e| e.to_string())?
                .flatten();
        let request_id = if let Some(remote) = saved {
            remote
        } else {
            let response = client
                .post(format!("{base}{path}"))
                .bearer_auth(key)
                .json(&body)
                .send()
                .await
                .map_err(|error| format!("xAI video request failed: {error}"))?;
            let status = response.status();
            let submitted: Value = response
                .json()
                .await
                .unwrap_or_else(|_| json!({"error": "invalid xAI response"}));
            if !status.is_success() {
                let text: String = submitted.to_string().chars().take(2_000).collect();
                return Err(format!("xAI video API returned {status}: {text}"));
            }
            let request_id = submitted
                .get("request_id")
                .or_else(|| submitted.get("id"))
                .and_then(Value::as_str)
                .ok_or("xAI video API returned no request_id")?;
            if !request_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                || request_id.is_empty()
            {
                return Err("invalid response id".into());
            }
            if let Some(id) = local {
                sqlx::query("UPDATE tool_runs SET remote_job=? WHERE request_id=? AND turn_id=? AND status='started'").bind(request_id).bind(id).bind(&context.turn_id).execute(&self.context.db).await.map_err(|e|e.to_string())?;
            }
            request_id.to_owned()
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(300);
        let result = loop {
            if std::time::Instant::now() >= deadline {
                return Err("xAI video generation timed out after 300s".into());
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
            let response = client
                .get(format!("{base}/videos/{request_id}"))
                .bearer_auth(key)
                .send()
                .await
                .map_err(|error| format!("xAI video poll failed: {error}"))?;
            let status = response.status();
            let payload: Value = response
                .json()
                .await
                .unwrap_or_else(|_| json!({"error": "invalid xAI response"}));
            if !status.is_success() {
                let text: String = payload.to_string().chars().take(2_000).collect();
                return Err(format!("xAI video poll returned {status}: {text}"));
            }
            let state = payload
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase();
            match state.as_str() {
                "done" | "completed" | "succeeded" | "success" => {
                    break payload;
                }
                "failed" | "error" | "cancelled" | "canceled" => {
                    let text: String = payload.to_string().chars().take(2_000).collect();
                    return Err(format!("xAI video generation failed: {text}"));
                }
                _ => continue,
            }
        };
        let url = result
            .get("video_url")
            .or_else(|| result.get("url"))
            .or_else(|| result.get("output").and_then(|value| value.get("url")))
            .or_else(|| result.get("video").and_then(|value| value.get("url")))
            .or_else(|| {
                result
                    .get("data")
                    .and_then(Value::as_array)
                    .and_then(|items| items.first())
                    .and_then(|item| item.get("url"))
            })
            .and_then(Value::as_str)
            .ok_or("xAI video result contained no URL")?;
        let (mime, data) = self.fetch_media(url, 128 * 1024 * 1024, true).await?;
        let extension = match mime.as_str() {
            "video/webm" => "webm",
            "video/quicktime" => "mov",
            _ => "mp4",
        };
        let name = format!("generated-{}.{}", uuid::Uuid::new_v4().simple(), extension);
        let file = self.store_file(context, &name, &mime, &data).await?;
        Ok(json!({
            "file": file,
            "prompt": prompt,
            "provider": "xai",
            "operation": operation,
            "model": self.context.config.xai_video_model,
            "request_id": request_id,
        }))
    }
}
