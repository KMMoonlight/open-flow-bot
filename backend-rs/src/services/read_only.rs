use crate::agent::{
    AgentRuntime,
    types::{Message, ProviderEvent},
};
use std::time::Duration;
use tokio::sync::mpsc;

pub(crate) struct Answer {
    pub text: Option<String>,
    pub tokens: Option<(i64, i64)>,
    pub estimated: bool,
}

pub(crate) async fn ask(
    runtime: &AgentRuntime,
    user: &str,
    provider: &str,
    model: &str,
    messages: Vec<Message>,
    input: i64,
    max_output: u32,
) -> Answer {
    let mut options = super::model_profiles::resolve(runtime, provider, model)
        .await
        .map(|caps| caps.options())
        .unwrap_or_default();
    options.max_output_tokens = Some(
        options
            .max_output_tokens
            .unwrap_or(max_output)
            .min(max_output),
    );
    let provider = super::model_budget::for_user(
        &runtime.db,
        &runtime.config,
        user,
        runtime.providers.get(provider),
    );
    let (sender, mut rx) = mpsc::channel(16);
    let mut answer = String::new();
    let mut usage = None;
    let mut invalid = false;
    let request = provider.stream_with_options(messages, vec![], model, options, sender);
    let read = async {
        while let Some(event) = rx.recv().await {
            match event {
                ProviderEvent::Text(part) if answer.len() < 64 * 1024 => {
                    answer.extend(part.chars().take(16_384));
                }
                ProviderEvent::ToolCalls(_) => invalid = true,
                ProviderEvent::Usage {
                    input_tokens,
                    output_tokens,
                } if input_tokens >= 0 && output_tokens >= 0 => {
                    usage = Some((input_tokens, output_tokens));
                }
                _ => {}
            }
        }
    };
    let result = tokio::time::timeout(Duration::from_secs(90), async {
        tokio::join!(request, read).0
    })
    .await;
    let success = matches!(result, Ok(Ok(()))) && !invalid && !answer.trim().is_empty();
    let estimated = usage.is_none() && (!answer.is_empty() || invalid);
    Answer {
        text: success.then(|| super::redact::redact(&answer)),
        tokens: usage.or_else(|| estimated.then(|| (input, super::tokens::estimate(&answer)))),
        estimated,
    }
}
