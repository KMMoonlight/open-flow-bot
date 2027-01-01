use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::*;
use super::{ToolCallContext, ToolRegistry};
use crate::agent::keys::{ApiKeyRing, should_rotate_key};
use crate::agent::providers::Provider;
use crate::agent::types::{ImageInput, Message, ProviderEvent};

impl ToolRegistry {
    pub(super) async fn image_generate(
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
        let size = arguments
            .get("size")
            .and_then(Value::as_str)
            .filter(|value| ["auto", "1024x1024", "1536x1024", "1024x1536"].contains(value))
            .unwrap_or("1024x1024");
        let image_url = arguments.get("image_url").and_then(Value::as_str);
        let references: Vec<String> = arguments
            .get("reference_image_urls")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .take(4)
                    .collect()
            })
            .unwrap_or_default();
        if image_url.is_some() && !references.is_empty() {
            return Err("use image_url or reference_image_urls, not both".into());
        }
        let mut uploads: Vec<(String, Vec<u8>)> = Vec::new();
        if let Some(url) = image_url {
            uploads.push(self.fetch_media(url, 10 * 1024 * 1024, false).await?);
        }
        for url in &references {
            uploads.push(self.fetch_media(url, 10 * 1024 * 1024, false).await?);
        }
        if self.context.config.image_provider == "fal" {
            return self
                .image_generate_fal(prompt, size, uploads, context)
                .await;
        }
        let keys = self.context.config.openai_keys();
        if keys.is_empty() {
            return Err(
                "image_generate requires OPENAI_API_KEY (or an OpenAI-compatible image endpoint)"
                    .into(),
            );
        }
        let endpoint = if image_url.is_some() || !references.is_empty() {
            format!(
                "{}/images/edits",
                self.context.config.openai_base_url.trim_end_matches('/')
            )
        } else {
            format!(
                "{}/images/generations",
                self.context.config.openai_base_url.trim_end_matches('/')
            )
        };
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(180))
            .build()
            .map_err(|error| error.to_string())?;
        let model = self.context.config.openai_image_model.clone();
        let mut last_error = String::new();
        let mut payload: Option<Value> = None;
        for key in ApiKeyRing::new(keys).order() {
            let request = if uploads.is_empty() {
                client.post(&endpoint).bearer_auth(&key).json(&json!({
                    "model": model,
                    "prompt": prompt,
                    "n": 1,
                    "size": size,
                }))
            } else {
                let mut form = reqwest::multipart::Form::new()
                    .text("model", model.clone())
                    .text("prompt", prompt.to_string())
                    .text("n", "1");
                if size != "auto" {
                    form = form.text("size", size.to_string());
                }
                for (index, (mime, data)) in uploads.iter().enumerate() {
                    let extension = mime.rsplit('/').next().unwrap_or("png");
                    let part = reqwest::multipart::Part::bytes(data.clone())
                        .file_name(format!("image-{index}.{extension}"))
                        .mime_str(mime)
                        .map_err(|error| error.to_string())?;
                    form = if index == 0 {
                        form.part("image", part)
                    } else {
                        form.part("image[]", part)
                    };
                }
                client.post(&endpoint).bearer_auth(&key).multipart(form)
            };
            let request = match crate::agent::turn::execute::REQUEST_ID.try_with(Clone::clone) {
                Ok(id) => request.header("Idempotency-Key", id),
                Err(_) => request,
            };
            let response = request.send().await.map_err(|error| error.to_string())?;
            let status = response.status();
            let body: Value = response
                .json()
                .await
                .unwrap_or_else(|_| json!({"error": {"message": "invalid image response"}}));
            if status.is_success() {
                payload = Some(body);
                break;
            }
            last_error = format!("image API returned {status}: {body}");
            if !should_rotate_key(status) {
                break;
            }
        }
        let payload = payload.ok_or(last_error)?;
        let item = payload
            .get("data")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .ok_or("image API returned no data")?;
        let (mime, data) = if let Some(encoded) = item.get("b64_json").and_then(Value::as_str) {
            let data = STANDARD
                .decode(encoded)
                .map_err(|error| format!("invalid image data: {error}"))?;
            ("image/png".to_string(), data)
        } else if let Some(url) = item.get("url").and_then(Value::as_str) {
            self.fetch_media(url, 10 * 1024 * 1024, false).await?
        } else {
            return Err("image API returned neither b64_json nor url".into());
        };
        let name = format!("generated-{}.png", uuid::Uuid::new_v4().simple());
        let file = self.store_file(context, &name, &mime, &data).await?;
        Ok(json!({
            "file": file,
            "prompt": prompt,
            "provider": "openai",
            "model": model,
            "revised_prompt": item.get("revised_prompt").cloned().unwrap_or(Value::Null),
        }))
    }

    async fn image_generate_fal(
        &self,
        prompt: &str,
        size: &str,
        uploads: Vec<(String, Vec<u8>)>,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let key = self
            .context
            .config
            .fal_key
            .as_deref()
            .filter(|key| !key.trim().is_empty())
            .ok_or("image provider 'fal' requires FAL_KEY")?;
        let model = self.context.config.fal_image_model.clone();
        let image_size = match size {
            "1536x1024" => "landscape_4_3",
            "1024x1536" => "portrait_4_3",
            _ => "square_hd",
        };
        let mut payload = json!({
            "prompt": prompt,
            "num_images": 1,
            "image_size": image_size,
        });
        if !uploads.is_empty() {
            let urls: Vec<String> = uploads
                .iter()
                .map(|(mime, data)| format!("data:{mime};base64,{}", STANDARD.encode(data)))
                .collect();
            payload["image_urls"] = json!(urls);
        }
        let endpoint = format!(
            "{}/{}",
            self.context.config.fal_base_url.trim_end_matches('/'),
            model.trim_start_matches('/')
        );
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(180))
            .build()
            .map_err(|error| error.to_string())?;
        let response = client
            .post(&endpoint)
            .header("authorization", format!("Key {key}"))
            .json(&payload)
            .send()
            .await
            .map_err(|error| format!("fal request failed: {error}"))?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .unwrap_or_else(|_| json!({"error": "invalid fal response"}));
        if !status.is_success() {
            let text: String = body.to_string().chars().take(2_000).collect();
            return Err(format!("fal returned {status}: {text}"));
        }
        let image = body
            .get("images")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .or_else(|| body.get("image"))
            .ok_or("fal returned no image")?;
        let (mime, data) = if let Some(url) = image.get("url").and_then(Value::as_str) {
            self.fetch_media(url, 10 * 1024 * 1024, false).await?
        } else if let Some(encoded) = image.get("b64_json").and_then(Value::as_str) {
            let data = STANDARD
                .decode(encoded)
                .map_err(|error| format!("invalid fal image data: {error}"))?;
            ("image/png".to_string(), data)
        } else {
            return Err("fal returned neither url nor b64_json".into());
        };
        let name = format!("generated-{}.png", uuid::Uuid::new_v4().simple());
        let file = self.store_file(context, &name, &mime, &data).await?;
        Ok(json!({
            "file": file,
            "prompt": prompt,
            "provider": "fal",
            "model": model,
        }))
    }

    pub(super) async fn analyze_image(
        &self,
        context: &ToolCallContext,
        image: ImageInput,
        prompt: &str,
    ) -> Result<String, String> {
        let (primary_provider, primary_model) = self.base_tool_model(context).await;
        let routes = crate::agent::model_route::auxiliary_route_list(
            self.context.config.vision_provider.as_deref(),
            self.context.config.vision_model.as_deref(),
            self.context.config.vision_fallback_provider.as_deref(),
            self.context.config.vision_fallback_model.as_deref(),
            &primary_provider,
            &primary_model,
        );
        let providers = self.provider_router();
        let mut errors = vec![];
        for (provider_name, model) in routes {
            if !providers.is_available(&provider_name) {
                errors.push(format!(
                    "vision provider '{provider_name}' is not configured"
                ));
                continue;
            }
            match Self::analyze_image_with(
                crate::services::model_budget::for_user(
                    &self.context.db,
                    &self.context.config,
                    &context.user_id,
                    providers.get(&provider_name),
                ),
                &model,
                image.clone(),
                prompt,
            )
            .await
            {
                Ok(text) => return Ok(text),
                Err(error) => errors.push(error),
            }
        }
        Err(errors
            .into_iter()
            .next()
            .unwrap_or_else(|| "vision is not configured".into()))
    }

    async fn analyze_image_with(
        provider: std::sync::Arc<dyn Provider>,
        model: &str,
        image: ImageInput,
        prompt: &str,
    ) -> Result<String, String> {
        let message = Message {
            images: vec![image],
            ..Message::user(prompt)
        };
        let (tx, mut rx) = mpsc::channel::<ProviderEvent>(32);
        let model_for_task = model.to_string();
        let task = tokio::spawn(async move {
            provider
                .stream(vec![message], vec![], &model_for_task, tx)
                .await
        });
        let mut text = String::new();
        let deadline = tokio::time::sleep(Duration::from_secs(120));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline => {
                    task.abort();
                    return Err("vision request timed out".into());
                }
                event = rx.recv() => {
                    match event {
                        Some(ProviderEvent::Text(delta)) => text.push_str(&delta),
                        Some(ProviderEvent::Done) | None => break,
                        _ => {}
                    }
                }
            }
        }
        let _ = task.await;
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err("vision model returned an empty response".into());
        }
        Ok(text.chars().take(20_000).collect())
    }
}
