use super::reasoning::{self, Reasoning};
use serde_json::Value;

#[derive(Clone)]
pub(crate) struct Capabilities {
    pub context_window: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub supports_images: Option<bool>,
    pub supports_reasoning: Option<bool>,
    pub supports_reasoning_effort: Option<bool>,
    pub supports_tools: Option<bool>,
    pub reasoning: Reasoning,
    pub adaptive: bool,
    pub preferred_effort: Option<String>,
}

pub(crate) const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

pub(crate) fn levels<'a>(values: impl Iterator<Item = &'a str>) -> Vec<&'static str> {
    let mut result = Vec::new();
    for value in values {
        if let Some(level) = LEVELS.into_iter().find(|v| *v == value)
            && !result.contains(&level)
        {
            result.push(level);
        }
    }
    result
}

fn limit(item: &Value, paths: &[&str]) -> Option<i64> {
    paths
        .iter()
        .filter_map(|path| item.pointer(path))
        .find_map(|v| {
            v.as_i64()
                .or_else(|| v.as_str()?.parse().ok())
                .filter(|n| *n > 0 && *n <= i64::from(u32::MAX))
        })
}

fn flag(item: &Value, paths: &[&str]) -> Option<bool> {
    paths
        .iter()
        .filter_map(|p| item.pointer(p))
        .find_map(|v| v.as_bool().or_else(|| v["supported"].as_bool()))
}

fn contains(item: &Value, paths: &[&str], names: &[&str]) -> Option<bool> {
    paths
        .iter()
        .filter_map(|p| item.pointer(p))
        .filter_map(Value::as_array)
        .find(|items| items.iter().any(Value::is_string))
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .any(|v| names.iter().any(|n| v.eq_ignore_ascii_case(n)))
        })
}

fn known_tools(id: &str) -> Option<bool> {
    let model = reasoning::name(id);
    if reasoning::deepseek(model) || reasoning::adaptive_claude(model) {
        return Some(true);
    }
    match model {
        "gpt-4o"
        | "gpt-4o-mini"
        | "gpt-4.1"
        | "gpt-4.1-mini"
        | "gpt-4.1-nano"
        | "gpt-5"
        | "gpt-5-mini"
        | "gpt-5-nano"
        | "gpt-5.1"
        | "gpt-5.2"
        | "gpt-5.4"
        | "gpt-5.4-mini"
        | "gpt-5.4-nano"
        | "gpt-5.5"
        | "o3"
        | "o3-mini"
        | "o4-mini"
        | "claude-3-7-sonnet"
        | "claude-opus-4"
        | "claude-sonnet-4"
        | "claude-opus-4-1"
        | "claude-sonnet-4-5"
        | "claude-opus-4-5"
        | "claude-haiku-4-5"
        | "gemini-2.5-pro"
        | "gemini-2.5-flash"
        | "gemini-2.5-flash-lite"
        | "gemini-3-pro-preview"
        | "gemini-3-flash-preview"
        | "gemini-3.1-pro-preview"
        | "gemini-3.1-flash-lite" => Some(true),
        _ => None,
    }
}

impl Capabilities {
    pub fn for_model(protocol: &str, id: &str, item: &Value) -> Self {
        let context_window = limit(
            item,
            &[
                "/context_window",
                "/context_length",
                "/max_context_length",
                "/max_context_tokens",
                "/max_input_tokens",
                "/inputTokenLimit",
                "/input_token_limit",
                "/max_model_len",
                "/top_provider/context_length",
                "/capabilities/context_window",
                "/limits/context_window",
            ],
        );
        let max_output_tokens = limit(
            item,
            &[
                "/max_output_tokens",
                "/max_completion_tokens",
                "/outputTokenLimit",
                "/output_token_limit",
                "/top_provider/max_completion_tokens",
                "/capabilities/max_output_tokens",
                "/limits/max_output_tokens",
                "/max_tokens",
            ],
        );
        let supports_images = flag(
            item,
            &[
                "/supports_images",
                "/supports_vision",
                "/supports_image_input",
                "/vision",
                "/capabilities/image_input",
                "/capabilities/vision",
                "/capabilities/images",
                "/capabilities/supports_images",
            ],
        )
        .or_else(|| {
            contains(
                item,
                &[
                    "/input_modalities",
                    "/inputModalities",
                    "/architecture/input_modalities",
                    "/modalities/input",
                ],
                &["image", "images", "vision"],
            )
        });
        let supports_tools = flag(
            item,
            &[
                "/supports_tools",
                "/supports_tool_calls",
                "/supports_tool_calling",
                "/supports_function_calling",
                "/tool_calling",
                "/function_calling",
                "/capabilities/supports_tools",
                "/capabilities/tool_calling",
                "/capabilities/tools",
                "/capabilities/function_calling",
            ],
        )
        .or_else(|| {
            contains(
                item,
                &["/supported_parameters"],
                &["tools", "tool_choice", "functions"],
            )
        })
        .or_else(|| known_tools(id));
        let mut reasoning = reasoning::capabilities(protocol, id);
        let mut supports_reasoning = flag(
            item,
            &[
                "/supports_reasoning",
                "/supports_thinking",
                "/thinking",
                "/reasoning",
                "/capabilities/thinking",
                "/capabilities/reasoning",
                "/capabilities/supports_reasoning",
            ],
        )
        .or_else(|| {
            contains(
                item,
                &["/supported_parameters"],
                &[
                    "reasoning",
                    "reasoning_effort",
                    "include_reasoning",
                    "thinking",
                ],
            )
            .filter(|v| *v)
        });
        let mut supports_reasoning_effort = flag(
            item,
            &[
                "/supports_reasoning_effort",
                "/supports_effort",
                "/capabilities/effort",
                "/capabilities/reasoning_effort",
                "/capabilities/supports_reasoning_effort",
                "/effort",
                "/reasoning_effort",
            ],
        )
        .or_else(|| {
            contains(item, &["/supported_parameters"], &["reasoning_effort"]).filter(|v| *v)
        });
        let declared = [
            "/effort/supported_levels",
            "/reasoning_effort/supported_levels",
            "/reasoning/supported_levels",
            "/capabilities/effort/supported_levels",
            "/supported_reasoning_efforts",
            "/reasoning_efforts",
            "/reasoning_effort_levels",
            "/efforts",
        ]
        .iter()
        .filter_map(|path| item.pointer(path))
        .find_map(Value::as_array);
        let flags = &item["capabilities"]["effort"];
        let adaptive = flag(item, &["/capabilities/thinking/types/adaptive"])
            .unwrap_or_else(|| reasoning::adaptive_claude(id));
        if let Some(values) = declared {
            reasoning.levels = levels(values.iter().filter_map(Value::as_str));
            if values.is_empty() {
                supports_reasoning_effort = Some(false);
            }
        } else if LEVELS.iter().any(|k| !flags[*k].is_null()) {
            reasoning.levels = LEVELS
                .into_iter()
                .filter(|k| flag(&flags[*k], &[""]) == Some(true))
                .collect();
        }
        if !reasoning.levels.is_empty() || supports_reasoning_effort == Some(true) {
            supports_reasoning.get_or_insert(true);
        }
        if supports_reasoning == Some(false) {
            supports_reasoning_effort = Some(false);
        }
        if supports_reasoning_effort == Some(false) {
            reasoning.levels.clear();
        } else if !reasoning.levels.is_empty() {
            supports_reasoning_effort = Some(true);
            if reasoning::deepseek(id) && !reasoning.levels.contains(&"none") {
                reasoning.levels.insert(0, "none");
            }
        }
        reasoning.default = reasoning
            .levels
            .iter()
            .copied()
            .find(|v| {
                item["effort"]["default_level"] == *v
                    || item["default_reasoning_effort"] == *v
                    || item["reasoning_effort"]["default_level"] == *v
            })
            .or_else(|| reasoning.default.filter(|v| reasoning.levels.contains(v)));
        Self {
            context_window,
            max_output_tokens,
            supports_images,
            supports_tools,
            supports_reasoning,
            supports_reasoning_effort,
            reasoning,
            adaptive,
            preferred_effort: None,
        }
    }

    pub fn options(&self) -> super::providers::RequestOptions {
        super::providers::RequestOptions {
            reasoning_effort: self.preferred_effort.clone(),
            max_output_tokens: self.max_output_tokens.and_then(|v| u32::try_from(v).ok()),
            adaptive: self.adaptive,
            validated_effort: !self.reasoning.levels.is_empty(),
            disable_thinking: self.supports_reasoning == Some(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn model_tools_prefer_declarations_then_known_ids() {
        let tools = |id, item| Capabilities::for_model("chat", id, &item).supports_tools;
        for id in [
            "deepseek-flash",
            "deepseek/deepseek-v4-pro",
            "gpt-4o-mini-2024-07-18",
            "claude-sonnet-4-6",
            "gemini-2.5-flash",
        ] {
            assert_eq!(tools(id, Value::Null), Some(true));
            assert_eq!(tools(id, json!({"supports_tools":false})), Some(false));
            assert_eq!(
                tools(id, json!({"supported_parameters":["temperature"]})),
                Some(false)
            );
        }
        assert_eq!(
            tools("deepseek-flash-other", json!({"name":"deepseek-flash"})),
            None
        );
        assert_eq!(
            tools(
                "other",
                json!({"capabilities":{"tools":{"supported":true}}})
            ),
            Some(true)
        );
        assert_eq!(
            tools(
                "other",
                json!({"api_capabilities":{"anthropic_messages":{"tool_update":"addition-only"}}})
            ),
            None
        );
    }

    #[test]
    fn model_capabilities_distinguish_unknown_fixed_and_disabled_reasoning() {
        let unknown = Capabilities::for_model("chat", "alias", &Value::Null);
        assert_eq!(unknown.supports_reasoning, None);
        assert_eq!(unknown.supports_images, None);
        assert_eq!(unknown.supports_reasoning_effort, None);
        let fixed = Capabilities::for_model(
            "chat",
            "deepseek-flash",
            &json!({
                "supports_reasoning": true, "supports_reasoning_effort": false, "input_modalities":["text"],
                "context_window":1048576,"max_output_tokens":393216
            }),
        );
        assert_eq!(fixed.context_window, Some(1048576));
        assert_eq!(fixed.max_output_tokens, Some(393216));
        assert_eq!(fixed.supports_images, Some(false));
        assert_eq!(fixed.supports_reasoning, Some(true));
        assert_eq!(fixed.supports_reasoning_effort, Some(false));
        assert!(fixed.reasoning.levels.is_empty());
        let off = Capabilities::for_model(
            "chat",
            "deepseek-flash",
            &json!({
                "supports_reasoning":false, "effort":{"supported_levels":["low","high"]},"context_window":-1,"max_output_tokens":0
            }),
        );
        assert!(off.reasoning.levels.is_empty());
        assert!(off.options().disable_thinking);
        assert_eq!((off.context_window, off.max_output_tokens), (None, None));
    }

    #[test]
    fn model_capabilities_read_provider_formats() {
        let gemini = Capabilities::for_model(
            "gemini",
            "custom",
            &json!({
                "inputTokenLimit":128000, "outputTokenLimit":4096, "thinking":true
            }),
        );
        assert_eq!(
            (gemini.context_window, gemini.max_output_tokens),
            (Some(128000), Some(4096))
        );
        assert_eq!(gemini.supports_reasoning, Some(true));
        assert!(gemini.reasoning.levels.is_empty());
        let router = Capabilities::for_model(
            "chat",
            "custom",
            &json!({
                "architecture":{"input_modalities":["text","image"]},"context_length":65536,
                "supported_parameters":["tools","reasoning"],"top_provider":{"max_completion_tokens":8192}
            }),
        );
        assert_eq!(
            (router.context_window, router.max_output_tokens),
            (Some(65536), Some(8192))
        );
        assert_eq!(router.supports_images, Some(true));
        assert_eq!(router.supports_tools, Some(true));
        assert_eq!(router.supports_reasoning, Some(true));
        let claude = Capabilities::for_model(
            "anthropic",
            "custom",
            &json!({
                "max_input_tokens":200000,"max_tokens":32000,"capabilities":{
                    "image_input":{"supported":true},"thinking":{"supported":true,"types":{"adaptive":{"supported":true}}},
                    "effort":{"supported":true,"low":{"supported":true},"medium":{"supported":false},"high":{"supported":true}}
                }
            }),
        );
        assert_eq!(claude.context_window, Some(200000));
        assert_eq!(claude.max_output_tokens, Some(32000));
        assert_eq!(claude.reasoning.levels, ["low", "high"]);
        assert!(claude.options().adaptive);
        assert_eq!(claude.supports_images, Some(true));
    }
}
