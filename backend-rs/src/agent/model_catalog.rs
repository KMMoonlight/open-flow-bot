use super::Provider;
use super::keys::{ApiKeyRing, should_rotate_key};
use super::model_capabilities::Capabilities;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

pub struct Model {
    pub id: String,
    pub name: Option<String>,
    pub(crate) capabilities: Capabilities,
}

#[derive(Clone, Default)]
pub(crate) struct Snapshot {
    pub models: Arc<Vec<Model>>,
    pub current: bool,
}

#[derive(Default)]
pub(crate) struct Catalog {
    snapshot: RwLock<Snapshot>,
    checked: tokio::sync::Mutex<Option<(Instant, bool)>>,
}

impl Catalog {
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub async fn refresh(&self, provider: &dyn Provider, force: bool) {
        let start = Instant::now();
        let mut checked = self.checked.lock().await;
        if let Some((at, ok)) = *checked {
            let ttl = Duration::from_secs(if ok { 300 } else { 30 });
            if at >= start || (!force && at.elapsed() < ttl) {
                return;
            }
        }
        let models = tokio::time::timeout(Duration::from_secs(5), provider.list_models())
            .await
            .unwrap_or_default();
        let ok = !models.is_empty();
        let mut snapshot = self.snapshot.write().unwrap_or_else(|e| e.into_inner());
        if ok {
            snapshot.models = Arc::new(models);
        }
        snapshot.current = ok;
        *checked = Some((Instant::now(), ok));
    }

    pub fn seeded(models: Vec<Model>) -> Self {
        Self {
            snapshot: RwLock::new(Snapshot {
                models: Arc::new(models),
                current: true,
            }),
            checked: tokio::sync::Mutex::new(Some((Instant::now(), true))),
        }
    }
}

fn parse_model(protocol: &str, item: &Value) -> Option<Model> {
    let raw = item["id"]
        .as_str()
        .or_else(|| item.as_str())
        .or_else(|| item["name"].as_str())?
        .trim();
    let id = if protocol == "gemini" {
        raw.strip_prefix("models/").unwrap_or(raw)
    } else {
        raw
    };
    if id.is_empty()
        || id.len() > 200
        || id.chars().any(|c| c.is_whitespace() || c.is_control())
        || id.starts_with("text-embedding-")
        || id.starts_with("whisper-")
        || id.starts_with("tts-")
        || id.starts_with("sora-")
        || id.starts_with("gpt-realtime")
        || id.starts_with("gpt-audio")
        || id.starts_with("gpt-4o-transcribe")
        || id.starts_with("gpt-4o-mini-transcribe")
        || id.starts_with("gpt-4o-mini-tts")
        || id.starts_with("dall-e-")
        || id.starts_with("gpt-image-")
        || id.contains("-moderation-")
        || item["supportedGenerationMethods"]
            .as_array()
            .is_some_and(|methods| !methods.iter().any(|v| v == "generateContent"))
        || item["output_modalities"]
            .as_array()
            .is_some_and(|outputs| !outputs.iter().any(|v| v == "text"))
    {
        return None;
    }
    let name = [
        item.get("name").filter(|_| item["id"].is_string()),
        item.get("display_name"),
        item.get("displayName"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .map(str::trim)
    .find(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
    .map(str::to_owned);
    Some(Model {
        id: id.to_owned(),
        name,
        capabilities: Capabilities::for_model(protocol, id, item),
    })
}

pub(crate) async fn discover(
    protocol: &str,
    base_url: &str,
    keys: &ApiKeyRing,
    bearer: bool,
    extra: &[(String, String)],
) -> Vec<Model> {
    let Ok(client) = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4))
        .build()
    else {
        return vec![];
    };
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let fetch = async {
        let mut models = Vec::new();
        let mut seen = HashSet::new();
        let mut cursor = None::<String>;
        let mut budget = 8 * 1024 * 1024;
        for _ in 0..16 {
            let mut page = None;
            for key in keys.configured() {
                let mut req = client.get(&url);
                if protocol == "anthropic" {
                    req = req.header("anthropic-version", "2023-06-01");
                }
                req = match protocol {
                    "gemini" => req.header("x-goog-api-key", key),
                    "anthropic" if !bearer => req.header("x-api-key", key),
                    _ => req.bearer_auth(key),
                };
                for (name, value) in extra {
                    req = req.header(name, value);
                }
                if let Some(token) = &cursor {
                    let key = if protocol == "gemini" {
                        "pageToken"
                    } else {
                        "after_id"
                    };
                    req = req.query(&[(key, token)]);
                }
                let mut res = req.send().await.ok()?;
                if should_rotate_key(res.status()) {
                    continue;
                }
                if !res.status().is_success() {
                    return None;
                }
                let mut body = Vec::new();
                while let Some(chunk) = res.chunk().await.ok()? {
                    if chunk.len() > budget {
                        return None;
                    }
                    budget -= chunk.len();
                    body.extend_from_slice(&chunk);
                }
                page = Some(serde_json::from_slice::<Value>(&body).ok()?);
                break;
            }
            let page = page?;
            let items = page["data"]
                .as_array()
                .or_else(|| page["models"].as_array())
                .or_else(|| page.as_array())?;
            for mut model in items.iter().filter_map(|v| parse_model(protocol, v)) {
                if keys.configured().iter().any(|key| model.id == *key) {
                    continue;
                }
                model.name = model.name.filter(|name| {
                    !keys
                        .configured()
                        .iter()
                        .any(|key| name.contains(key.as_str()))
                });
                if seen.insert(model.id.clone()) {
                    models.push(model);
                }
            }
            let next = match protocol {
                "gemini" => page["nextPageToken"].as_str(),
                "anthropic" if page["has_more"] == true => page["last_id"].as_str(),
                _ => None,
            }
            .filter(|token| !token.is_empty());
            if next.is_none() || next == cursor.as_deref() {
                break;
            }
            cursor = next.map(str::to_owned);
        }
        Some(models)
    };
    tokio::time::timeout(Duration::from_secs(5), fetch)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn model_names_are_separate_from_request_ids() {
        for (protocol, data, id, name) in [
            (
                "chat",
                json!({"id":"deepseek-flash", "name":" DeepSeek-V4.1-Flash ", "display_name":"other"}),
                "deepseek-flash",
                Some("DeepSeek-V4.1-Flash"),
            ),
            (
                "gemini",
                json!({"name":"models/gemini-2.5-flash","displayName":"Gemini Flash"}),
                "gemini-2.5-flash",
                Some("Gemini Flash"),
            ),
            (
                "anthropic",
                json!({"id":"claude-sonnet-4-6","display_name":"Claude Sonnet 4.6"}),
                "claude-sonnet-4-6",
                Some("Claude Sonnet 4.6"),
            ),
            (
                "chat",
                json!({"id":"org/model","name":"  "}),
                "org/model",
                None,
            ),
            (
                "chat",
                json!({"id":"org/model","name":"broken\nname"}),
                "org/model",
                None,
            ),
            ("gemini", json!({"name":"models/custom"}), "custom", None),
        ] {
            let model = parse_model(protocol, &data).unwrap();
            assert_eq!(model.id, id);
            assert_eq!(model.name.as_deref(), name);
        }
    }

    #[test]
    fn catalog_applies_effort_metadata_and_falls_back_to_known_ids() {
        let entry = parse_model("chat", &json!({
            "id": "deepseek-flash",
            "effort": {"supported_levels": ["low", "high", "max", "max", "invalid"], "default_level": "low"}
        })).unwrap();
        assert_eq!(
            entry.capabilities.reasoning.levels,
            ["none", "low", "high", "max"]
        );
        assert_eq!(entry.capabilities.reasoning.default, Some("low"));
        let entry = parse_model("chat", &json!({"id":"deepseek-flash"})).unwrap();
        assert_eq!(entry.capabilities.reasoning.default, Some("high"));
        let entry = parse_model(
            "chat",
            &json!({"id":"gpt-5", "effort":{"supported_levels":[]}}),
        )
        .unwrap();
        assert!(entry.capabilities.reasoning.levels.is_empty());
        assert!(entry.capabilities.reasoning.default.is_none());
    }

    #[test]
    fn catalog_preserves_qualified_ids_and_filters_non_chat_models() {
        let gemini = json!({"name":"models/gemini-2.5-flash","supportedGenerationMethods":["generateContent"]});
        assert_eq!(
            parse_model("gemini", &gemini).unwrap().id,
            "gemini-2.5-flash"
        );
        assert_eq!(
            parse_model("chat", &json!("org/model")).unwrap().id,
            "org/model"
        );
        for item in [
            json!({"id":"text-embedding-3-small"}),
            json!({"id":"custom","output_modalities":["image"]}),
            json!({"name":"models/embed","supportedGenerationMethods":["embedContent"]}),
            json!({"id":"bad id"}),
            json!(null),
            json!(""),
        ] {
            assert!(parse_model("gemini", &item).is_none());
        }
    }
}
