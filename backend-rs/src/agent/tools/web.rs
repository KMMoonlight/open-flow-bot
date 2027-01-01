use std::time::Duration;

use regex::Regex;
use serde_json::{Value, json};

use super::*;
use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn fetch_media(
        &self,
        url: &str,
        max_bytes: usize,
        allow_video: bool,
    ) -> Result<(String, Vec<u8>), String> {
        let parsed = reqwest::Url::parse(url).map_err(|error| format!("invalid URL: {error}"))?;
        let mut current_url = parsed;
        let mut response = None;
        for _ in 0..=5 {
            let client = public_client(
                &current_url,
                self.context.config.allow_private_urls,
                &self.context.config.web_blocklist,
                Duration::from_secs(120),
            )
            .await?;
            let current = client
                .get(current_url.clone())
                .send()
                .await
                .map_err(|error| format!("download failed: {error}"))?;
            if current.status().is_redirection() {
                let location = current
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or("download redirect without location")?;
                current_url = current_url
                    .join(location)
                    .map_err(|error| format!("invalid redirect: {error}"))?;
                continue;
            }
            response = Some(current);
            break;
        }
        let response = response.ok_or("download failed: too many redirects")?;
        if !response.status().is_success() {
            return Err(format!("download failed: HTTP {}", response.status()));
        }
        if let Some(length) = response.content_length()
            && length as usize > max_bytes
        {
            return Err(format!("media is larger than {} bytes", max_bytes));
        }
        let mut response = response;
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string();
        let mut data = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| format!("download failed: {error}"))?
        {
            if data.len() + chunk.len() > max_bytes {
                return Err(format!("media is larger than {} bytes", max_bytes));
            }
            data.extend_from_slice(&chunk);
        }
        let mime = if IMAGE_MIMES.contains(&content_type.as_str()) {
            content_type
        } else if let Some(sniffed) = Self::sniff_image_mime(&data) {
            sniffed.to_string()
        } else if allow_video
            && (content_type.starts_with("video/") || content_type == "application/octet-stream")
        {
            content_type
        } else {
            return Err(format!("unsupported media type: {content_type}"));
        };
        Ok((mime, data))
    }

    pub(super) async fn grep(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let pattern = arguments
            .get("pattern")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if pattern.is_empty() {
            return Err("pattern is required".into());
        }
        let path = arguments.get("path").and_then(Value::as_str).unwrap_or(".");
        let regex = arguments
            .get("regex")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let glob = arguments.get("glob").and_then(Value::as_str);
        let case_sensitive = arguments
            .get("case_sensitive")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let max_results = arguments
            .get("max_results")
            .and_then(Value::as_u64)
            .unwrap_or(100)
            .clamp(1, 500) as usize;
        self.context
            .executor
            .search(
                &context.executor_scope(),
                pattern,
                path,
                regex,
                glob,
                case_sensitive,
                max_results,
            )
            .await
    }

    pub(super) async fn glob(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let pattern = arguments
            .get("pattern")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if pattern.is_empty() {
            return Err("pattern is required".into());
        }
        let path = arguments.get("path").and_then(Value::as_str).unwrap_or(".");
        let max_results = arguments
            .get("max_results")
            .and_then(Value::as_u64)
            .unwrap_or(200)
            .clamp(1, 1_000) as usize;
        self.context
            .executor
            .glob(&context.executor_scope(), pattern, path, max_results)
            .await
    }

    pub(super) async fn session_search(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let query = arguments
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if query.chars().count() < 2 {
            return Err("query must be at least 2 characters".into());
        }
        let limit = arguments
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(10)
            .clamp(1, 50) as i64;
        let escaped = query
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let rows: Vec<(i64, String, String, String, String, String)> = sqlx::query_as(
            "SELECT m.seq, m.conversation_id, c.title, m.role, m.content, m.created_at \
             FROM messages m JOIN conversations c ON c.id = m.conversation_id \
             WHERE c.user_id = ? AND c.bot_id = ? AND m.draft_content IS NULL \
               AND m.content LIKE ? ESCAPE '\\' \
             ORDER BY m.created_at DESC LIMIT ?",
        )
        .bind(&context.user_id)
        .bind(&context.bot_id)
        .bind(format!("%{escaped}%"))
        .bind(limit)
        .fetch_all(&self.context.db)
        .await
        .map_err(|error| error.to_string())?;
        let hits: Vec<Value> = rows
            .into_iter()
            .map(
                |(seq, conversation_id, conversation_title, role, content, created_at)| {
                    json!({
                        "seq": seq,
                        "conversation_id": conversation_id,
                        "conversation_title": conversation_title,
                        "role": role,
                        "snippet": search_snippet(&content, query),
                        "created_at": created_at,
                    })
                },
            )
            .collect();
        Ok(json!({"query": query, "hits": hits}))
    }

    pub(super) async fn web_search(&self, arguments: &Value) -> Result<Value, String> {
        let query = arguments
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if query.is_empty() {
            return Err("query is required".into());
        }
        let base = self
            .context
            .config
            .searxng_url
            .as_ref()
            .ok_or(super::preflight::SEARCH_UNAVAILABLE)?;
        let count = arguments
            .get("count")
            .and_then(Value::as_u64)
            .unwrap_or(5)
            .clamp(1, 10) as usize;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|error| error.to_string())?;
        let response = client
            .get(format!("{}/search", base.trim_end_matches('/')))
            .query(&[("q", query), ("format", "json")])
            .send()
            .await
            .map_err(|error| {
                format!(
                    "web_search failed: {}. {}",
                    error.without_url(),
                    super::preflight::SEARCH_UNAVAILABLE
                )
            })?;
        if !response.status().is_success() {
            return Err(format!(
                "web_search returned {}. {}",
                response.status(),
                super::preflight::SEARCH_UNAVAILABLE
            ));
        }
        let data: Value = response.json().await.map_err(|error| {
            format!(
                "web_search returned invalid JSON: {}. {}",
                error.without_url(),
                super::preflight::SEARCH_UNAVAILABLE
            )
        })?;
        let results: Vec<Value> = data
            .get("results")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .take(count)
                    .map(|item| {
                        json!({
                            "title": item.get("title").and_then(Value::as_str).unwrap_or_default(),
                            "url": item.get("url").and_then(Value::as_str).unwrap_or_default(),
                            "snippet": item.get("content").and_then(Value::as_str).unwrap_or_default().chars().take(500).collect::<String>(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({"query": query, "results": results}))
    }

    pub(super) async fn web_extract(&self, arguments: &Value) -> Result<Value, String> {
        let raw = arguments
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let mut url = reqwest::Url::parse(raw).map_err(|_| "url must be http(s)".to_string())?;

        let mut response = None;
        for _ in 0..4 {
            let client = public_client(
                &url,
                self.context.config.allow_private_urls,
                &self.context.config.web_blocklist,
                Duration::from_secs(20),
            )
            .await?;
            let current = client
                .get(url.clone())
                .header(reqwest::header::USER_AGENT, "personal-agent/0.1")
                .send()
                .await
                .map_err(|error| format!("web_extract failed: {error}"))?;
            if current.status().is_redirection() {
                let location = current
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or("redirect without location")?;
                url = url.join(location).map_err(|error| error.to_string())?;
                response = Some(current);
                continue;
            }
            response = Some(current);
            break;
        }
        let response = response.ok_or("web_extract failed: no response")?;
        if !response.status().is_success() {
            return Err(format!("web_extract returned {}", response.status()));
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string();
        if !content_type.contains("text/html") && !content_type.contains("text/plain") {
            return Err(format!("unsupported content type: {content_type}"));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|error| format!("web_extract failed: {error}"))?;
        if bytes.len() > 2_000_000 {
            return Err("page is larger than 2MB".into());
        }
        let body = String::from_utf8_lossy(&bytes);
        if content_type.contains("text/plain") {
            return Ok(
                json!({"url": url.to_string(), "title": "", "text": body.chars().take(20_000).collect::<String>()}),
            );
        }
        let script = Regex::new(
            r"(?is)<script[^>]*>.*?</script>|<style[^>]*>.*?</style>|<noscript[^>]*>.*?</noscript>|<svg[^>]*>.*?</svg>",
        )
        .unwrap();
        let tags = Regex::new(r"(?s)<[^>]+>").unwrap();
        let text = script.replace_all(&body, " ");
        let text = tags.replace_all(&text, " ");
        let text = html_escape::decode_html_entities(&text);
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(json!({
            "url": url.to_string(),
            "title": html_title(&body),
            "text": text.chars().take(20_000).collect::<String>(),
        }))
    }
}

fn html_title(html: &str) -> String {
    static TITLE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(?is)<title[^>]*>(.*?)</title>").expect("valid title regex")
    });
    let Some(capture) = TITLE.captures(html) else {
        return String::new();
    };
    let text = capture
        .get(1)
        .map(|value| value.as_str())
        .unwrap_or_default();
    let text = tags_pattern().replace_all(text, " ");
    let text = html_escape::decode_html_entities(&text);
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(300)
        .collect()
}

fn tags_pattern() -> &'static Regex {
    static TAGS: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"(?s)<[^>]+>").expect("valid tag regex"));
    &TAGS
}

fn search_snippet(content: &str, query: &str) -> String {
    let lower = content.to_lowercase();
    let needle = query.to_lowercase();
    let mut start = lower.find(&needle).unwrap_or(0).saturating_sub(80);
    while start > 0 && !content.is_char_boundary(start) {
        start -= 1;
    }
    content
        .chars()
        .skip(content[..start].chars().count())
        .take(300)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_html_title_and_decodes_entities() {
        assert_eq!(
            html_title("<html><head><title> Hello &amp;  World </title></head></html>"),
            "Hello & World"
        );
        assert_eq!(html_title("<html><body>no title</body></html>"), "");
    }
}
