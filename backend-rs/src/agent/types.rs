use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    #[serde(default)]
    pub raw_arguments: String,
}

#[derive(Clone, Debug)]
pub struct ImageInput {
    pub mime: String,
    pub data_base64: String,
}

#[derive(Clone, Debug)]
pub struct Message {
    pub role: String,
    pub content: String,
    pub images: Vec<ImageInput>,
    pub tool_calls: Vec<ToolCall>,
    pub tool_call_id: Option<String>,
    /// Provider-native reasoning blocks (Anthropic thinking, Responses
    /// reasoning items) that must be sent back to continue a tool loop.
    pub reasoning: Vec<Value>,
}

impl Message {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".into(),
            content: content.into(),
            images: vec![],
            tool_calls: vec![],
            tool_call_id: None,
            reasoning: vec![],
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".into(),
            content: content.into(),
            images: vec![],
            tool_calls: vec![],
            tool_call_id: None,
            reasoning: vec![],
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".into(),
            content: content.into(),
            images: vec![],
            tool_calls: vec![],
            tool_call_id: None,
            reasoning: vec![],
        }
    }
}

#[derive(Debug)]
pub enum ProviderEvent {
    Text(String),
    ToolCalls(Vec<ToolCall>),
    /// A completed provider-native reasoning block/item.
    Reasoning(Value),
    Usage {
        input_tokens: i64,
        output_tokens: i64,
    },
    Done,
}
