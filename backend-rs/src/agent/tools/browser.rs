use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::services::browser_credentials;
use crate::services::secrets::SecretStore;

use super::*;
use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn browser(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        if !self.context.config.browser_enabled {
            return Err("browser is disabled; set BROWSER_ENABLED=1".into());
        }
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let session = context.conversation_id.trim();
        if session.is_empty() {
            return Err("browser requires an active conversation".into());
        }
        if action == "vault" {
            return self.browser_vault(arguments, context, session).await;
        }
        let mut payload = self.browser_payload(action, arguments, session).await?;
        crate::services::handoff::bind(&self.context, context, &mut payload).await?;
        let place = payload["environment"]["id"].as_str().map(str::to_owned);
        if let Some(effect) = arguments.get("_wency_effect") {
            payload["checked_target"] = effect.clone();
        }
        let result = self.context.executor.browser(payload).await?;
        if let Some(id) = place {
            let active = crate::db::browser_places::current(
                &self.context.db,
                &self.context.config,
                &context.user_id,
                session,
            )
            .await
            .map_err(|_| "browser authorization unavailable")?;
            if active.is_none_or(|r| r.id != id) {
                return Err("browser authorization expired".into());
            }
        }
        if action == "screenshot" {
            let encoded = result
                .get("png_base64")
                .and_then(Value::as_str)
                .ok_or("browser returned no screenshot")?;
            let data = STANDARD
                .decode(encoded)
                .map_err(|error| format!("invalid screenshot data: {error}"))?;
            let name = format!("browser-{}.png", uuid::Uuid::new_v4().simple());
            let file = self.store_file(context, &name, "image/png", &data).await?;
            return Ok(json!({
                "file": file,
                "url": result.get("url").cloned().unwrap_or(Value::Null),
                "title": result.get("title").cloned().unwrap_or(Value::Null),
                "width": result.get("width").cloned().unwrap_or(Value::Null),
                "height": result.get("height").cloned().unwrap_or(Value::Null),
            }));
        }
        if action == "download" {
            let encoded = result
                .get("data_base64")
                .and_then(Value::as_str)
                .ok_or("browser returned no download data")?;
            let data = STANDARD
                .decode(encoded)
                .map_err(|error| format!("invalid download data: {error}"))?;
            let raw_name = result
                .get("filename")
                .and_then(Value::as_str)
                .unwrap_or("download.bin");
            let name = std::path::Path::new(raw_name)
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("download.bin")
                .to_string();
            let mime = mime_guess::from_path(&name)
                .first_or_octet_stream()
                .to_string();
            let file = self.store_file(context, &name, &mime, &data).await?;
            return Ok(json!({"file": file, "bytes": data.len()}));
        }
        Ok(result)
    }

    pub(super) async fn browser_payload(
        &self,
        action: &str,
        arguments: &Value,
        session: &str,
    ) -> Result<Value, String> {
        let mut payload = json!({"action": action, "session": session});
        match action {
            "open" => {
                let url = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if url.is_empty() {
                    return Err("url is required".into());
                }
                let parsed =
                    reqwest::Url::parse(url).map_err(|_| "url must be http(s)".to_string())?;
                ensure_public_url(
                    &parsed,
                    self.context.config.allow_private_urls,
                    &self.context.config.web_blocklist,
                )
                .await?;
                payload["url"] = json!(url);
                if let Some(wait) = arguments.get("wait_ms").and_then(Value::as_u64) {
                    payload["wait_ms"] = json!(wait.min(10_000));
                }
            }
            "snapshot" => {
                let format = arguments
                    .get("format")
                    .and_then(Value::as_str)
                    .unwrap_or("text");
                if !["text", "html"].contains(&format) {
                    return Err("format must be text or html".into());
                }
                payload["format"] = json!(format);
            }
            "click" => {
                let selector = arguments
                    .get("selector")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if selector.is_empty() {
                    return Err("selector is required".into());
                }
                payload["selector"] = json!(selector);
            }
            "type" => {
                let selector = arguments
                    .get("selector")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if selector.is_empty() {
                    return Err("selector is required".into());
                }
                let text = arguments
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or("text is required")?;
                if text.chars().count() > 20_000 {
                    return Err("text is too long".into());
                }
                payload["selector"] = json!(selector);
                payload["text"] = json!(text);
                payload["submit"] = json!(
                    arguments
                        .get("submit")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                );
            }
            "back" | "forward" | "tabs" => {}
            "press" => {
                let key = arguments
                    .get("key")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if key.is_empty() || key.len() > 64 {
                    return Err("key is required (max 64 characters)".into());
                }
                payload["key"] = json!(key);
            }
            "scroll" => {
                let direction = arguments
                    .get("direction")
                    .and_then(Value::as_str)
                    .unwrap_or("down");
                if !["up", "down"].contains(&direction) {
                    return Err("direction must be up or down".into());
                }
                let amount = arguments
                    .get("amount")
                    .and_then(Value::as_u64)
                    .unwrap_or(600)
                    .clamp(1, 20_000);
                payload["direction"] = json!(direction);
                payload["amount"] = json!(amount);
            }
            "console" => {
                let limit = arguments
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(100)
                    .clamp(1, 500);
                payload["limit"] = json!(limit);
            }
            "get_images" => {
                let limit = arguments
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(50)
                    .clamp(1, 100);
                payload["limit"] = json!(limit);
            }
            "screenshot" => {
                payload["full_page"] = json!(
                    arguments
                        .get("full_page")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                );
            }
            "download" => {
                let selector = arguments
                    .get("selector")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if selector.is_empty() {
                    return Err("selector is required".into());
                }
                payload["selector"] = json!(selector);
            }
            "tab_new" => {
                if let Some(url) = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    let parsed =
                        reqwest::Url::parse(url).map_err(|_| "url must be http(s)".to_string())?;
                    ensure_public_url(
                        &parsed,
                        self.context.config.allow_private_urls,
                        &self.context.config.web_blocklist,
                    )
                    .await?;
                    payload["url"] = json!(url);
                }
                if let Some(format) = arguments.get("format").and_then(Value::as_str) {
                    if !["text", "html"].contains(&format) {
                        return Err("format must be text or html".into());
                    }
                    payload["format"] = json!(format);
                }
            }
            "tab_switch" | "tab_close" => {
                let index = arguments
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or("index is required")?;
                if index > 64 {
                    return Err("index is out of range".into());
                }
                payload["index"] = json!(index);
            }
            "exec" => {
                let code = arguments
                    .get("code")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("code is required")?;
                if code.chars().count() > MAX_EXEC_CODE_CHARS {
                    return Err(format!(
                        "code is too long (max {MAX_EXEC_CODE_CHARS} chars)"
                    ));
                }
                payload["code"] = json!(code);
            }
            "cdp" => {
                let method = arguments
                    .get("method")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("method is required")?;
                if !BROWSER_CDP_METHODS.contains(&method) {
                    return Err(format!("CDP method is not allowed: {method}"));
                }
                let params = match arguments.get("params") {
                    Some(value) if value.is_object() => value.clone(),
                    None => json!({}),
                    _ => return Err("params must be an object".into()),
                };
                if params.to_string().len() > MAX_CDP_PARAMS_CHARS {
                    return Err("params are too large".into());
                }
                payload["method"] = json!(method);
                payload["params"] = params;
            }
            "dialog" => {
                let operation = arguments
                    .get("operation")
                    .and_then(Value::as_str)
                    .unwrap_or("list");
                if !["list", "once", "clear"].contains(&operation) {
                    return Err("dialog operation must be list, once or clear".into());
                }
                payload["operation"] = json!(operation);
                if operation == "once" {
                    payload["accept"] = json!(
                        arguments
                            .get("accept")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                    );
                    if let Some(text) = arguments.get("prompt_text").and_then(Value::as_str) {
                        if text.chars().count() > 4_000 {
                            return Err("prompt_text is too long".into());
                        }
                        payload["prompt_text"] = json!(text);
                    }
                }
                if operation == "list" {
                    let limit = arguments
                        .get("limit")
                        .and_then(Value::as_u64)
                        .unwrap_or(20)
                        .clamp(1, 100);
                    payload["limit"] = json!(limit);
                }
            }
            "close" => {}
            _ => {
                return Err(
                    "action must be open, back, forward, snapshot, click, type, press, scroll, console, get_images, screenshot, download, tabs, tab_new, tab_switch, tab_close, exec, cdp, dialog, vault or close".into(),
                );
            }
        }
        Ok(payload)
    }

    async fn browser_vault(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
        session: &str,
    ) -> Result<Value, String> {
        let secrets = SecretStore::new(
            self.context.db.clone(),
            self.context.config.secrets_key.as_deref(),
            self.context.config.secrets_key_previous.as_deref(),
        );
        if !secrets.enabled() {
            return Err("browser vault is disabled; set SECRETS_KEY".into());
        }
        let operation = arguments
            .get("operation")
            .and_then(Value::as_str)
            .unwrap_or("list");
        match operation {
            "list" => {
                let credentials = browser_credentials::list(&secrets, &context.user_id).await?;
                Ok(json!({"credentials": credentials}))
            }
            "delete" => {
                let site = arguments
                    .get("site")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("site is required for vault delete")?;
                let deleted = browser_credentials::delete(&secrets, &context.user_id, site).await?;
                Ok(json!({"site": browser_credentials::normalize_site(site)?, "deleted": deleted}))
            }
            "fill" => {
                let site = arguments
                    .get("site")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("site is required for vault fill")?;
                let Some(credential) =
                    browser_credentials::get(&secrets, &context.user_id, site).await?
                else {
                    return Err(format!(
                        "no saved browser credential for {}",
                        browser_credentials::normalize_site(site)?
                    ));
                };
                let mut payload = json!({
                    "action": "vault_fill",
                    "session": session,
                    "site": credential.site,
                    "username": credential.username,
                    "password": credential.password,
                    "submit": arguments.get("submit").and_then(Value::as_bool).unwrap_or(false),
                });
                if let Some(scheme) = credential.scheme.as_deref() {
                    payload["scheme"] = json!(scheme);
                }
                if let Some(port) = credential.port {
                    payload["port"] = json!(port);
                }
                let username_selector = arguments
                    .get("username_selector")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .or(credential.username_selector);
                let password_selector = arguments
                    .get("password_selector")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .or(credential.password_selector);
                if let Some(selector) = username_selector {
                    payload["username_selector"] = json!(selector);
                }
                if let Some(selector) = password_selector {
                    payload["password_selector"] = json!(selector);
                }
                crate::services::handoff::bind(&self.context,context,&mut payload).await?;
                self.context.executor.browser(payload).await
            }
            "save" => Err(
                "save browser credentials through PUT /v1/browser/credentials so the password never enters the conversation".into(),
            ),
            other => Err(format!("unknown vault operation: {other}")),
        }
    }
}
