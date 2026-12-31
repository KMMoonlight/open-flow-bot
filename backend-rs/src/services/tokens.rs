use crate::agent::types::Message;

pub const CONTEXT_SUMMARY_PREFIX: &str = "## Earlier conversation summary";

fn is_context_summary(message: &Message) -> bool {
    message.role == "user" && message.content.starts_with(CONTEXT_SUMMARY_PREFIX)
}

pub fn estimate(text: &str) -> i64 {
    let mut ascii = 0i64;
    let mut other = 0i64;
    for value in text.chars() {
        if value.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
    }
    (ascii + 3) / 4 + other
}

pub fn estimate_messages(messages: &[Message]) -> i64 {
    messages
        .iter()
        .map(|message| {
            let calls: i64 = message
                .tool_calls
                .iter()
                .map(|call| estimate(&call.arguments.to_string()) + 8)
                .sum();
            let images = message.images.len() as i64 * 1_500;
            let reasoning = message
                .reasoning
                .iter()
                .map(|block| estimate(&block.to_string()))
                .sum::<i64>();
            estimate(&message.content) + calls + images + reasoning + 4
        })
        .sum()
}

pub fn compact_tool_results(messages: &mut [Message], keep_recent: usize, max_chars: usize) {
    let tool_indexes: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message.role == "tool")
        .map(|(index, _)| index)
        .collect();
    let compact = tool_indexes.len().saturating_sub(keep_recent);
    for index in tool_indexes.into_iter().take(compact) {
        if messages[index].content.chars().count() <= max_chars {
            continue;
        }
        let head: String = messages[index].content.chars().take(max_chars).collect();
        messages[index].content = format!("{head}\n… [tool output compacted]");
    }
}

pub(crate) fn pair_tool_history(messages: &mut Vec<Message>) {
    let mut history = std::mem::take(messages).into_iter().peekable();
    messages.reserve(history.len());
    while let Some(mut message) = history.next() {
        if message.role == "tool" {
            continue;
        }
        if message.tool_calls.is_empty() {
            messages.push(message);
            continue;
        }
        let mut results = Vec::new();
        while let Some(result) = history.next_if(|m| m.role == "tool") {
            if let Some(id) = result.tool_call_id.as_deref()
                && message.tool_calls.iter().any(|c| c.id == id)
            {
                results.push(result);
            }
        }
        message.tool_calls.retain(|c| {
            results
                .iter()
                .any(|m| m.tool_call_id.as_deref() == Some(&c.id))
        });
        if !message.tool_calls.is_empty() || !message.content.is_empty() {
            messages.push(message);
            messages.extend(results);
        }
    }
}

pub(crate) fn message_budget(window: i64, tool_tokens: i64) -> i64 {
    (window - tool_tokens).max(1)
}

pub(crate) fn excerpt(text: &str, budget: i64) -> String {
    if estimate(text) <= budget {
        return text.to_owned();
    }
    let marker = "\n…\n";
    let left = (budget - estimate(marker)).max(0) / 2;
    let right = (budget - estimate(marker) - left).max(0);
    let mut output: String = text.chars().take(left as usize).collect();
    if budget >= estimate(marker) {
        output.push_str(marker);
    }
    let tail: Vec<_> = text.chars().rev().take(right as usize).collect();
    output.extend(tail.into_iter().rev());
    output
}

pub fn trim_messages(messages: &mut Vec<Message>, max_tokens: i64) {
    if max_tokens <= 0 || messages.len() <= 1 || estimate_messages(messages) <= max_tokens {
        return;
    }
    let start = messages
        .iter()
        .take_while(|m| m.role == "system" || is_context_summary(m))
        .count();
    let mut excess = estimate_messages(messages) - max_tokens;
    while excess > 0 {
        let Some(next) = (start + 1..messages.len()).find(|&i| messages[i].role == "user") else {
            break;
        };
        excess -= estimate_messages(&messages[start..next]);
        messages.drain(start..next);
    }
    if excess <= 0 {
        return;
    }
    for m in messages.iter_mut().filter(|m| is_context_summary(m)) {
        let body = m.content.trim_start_matches(CONTEXT_SUMMARY_PREFIX);
        let size = estimate(body);
        let shorter = excerpt(body, (size - excess).max(0));
        excess -= size - estimate(&shorter);
        m.content = format!("{CONTEXT_SUMMARY_PREFIX}{shorter}");
    }
    let mut sizes: Vec<_> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| m.role == "tool")
        .map(|(i, m)| (estimate(&m.content), i))
        .collect();
    sizes.sort_unstable();
    for (index, &(size, i)) in sizes.iter().enumerate() {
        if excess <= 0 {
            break;
        }
        let remaining = (sizes.len() - index) as i64;
        let target = (size - (excess + remaining - 1) / remaining).max(8);
        if target < size {
            let shorter = excerpt(&messages[i].content, target);
            excess -= size - estimate(&shorter);
            messages[i].content = shorter;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_ascii_and_cjk() {
        assert_eq!(estimate("abcdefgh"), 2);
        assert_eq!(estimate("你好"), 2);
        assert_eq!(estimate(""), 0);
    }

    #[test]
    fn compacts_only_old_tool_results() {
        let mut messages = vec![
            Message::system("system"),
            Message::user("u1"),
            Message {
                role: "tool".into(),
                content: "x".repeat(2_000),
                images: vec![],
                tool_calls: vec![],
                tool_call_id: Some("c1".into()),
                reasoning: vec![],
            },
            Message::assistant("ok"),
            Message {
                role: "tool".into(),
                content: "y".repeat(2_000),
                images: vec![],
                tool_calls: vec![],
                tool_call_id: Some("c2".into()),
                reasoning: vec![],
            },
        ];
        compact_tool_results(&mut messages, 1, 100);
        assert!(messages[2].content.len() < 200);
        assert!(messages[2].content.contains("compacted"));
        assert_eq!(messages[4].content.len(), 2_000);
    }

    #[test]
    fn oversized_tool_output_keeps_the_user_and_matching_tool_calls() {
        let mut call = Message::assistant("");
        for id in ["old", "last", "never-started"] {
            call.tool_calls.push(crate::agent::types::ToolCall {
                id: id.into(),
                name: "web_search".into(),
                arguments: serde_json::json!({}),
                raw_arguments: "{}".into(),
            });
        }
        let result = |id: &str, content: String| Message {
            role: "tool".into(),
            tool_call_id: Some(id.into()),
            content,
            ..Message::assistant("")
        };
        let mut messages = vec![
            Message::system("prompt"),
            Message::user("question"),
            call,
            result("old", format!("first{}end", "信息".repeat(8_000))),
            result("last", "ok".into()),
        ];
        pair_tool_history(&mut messages);
        trim_messages(&mut messages, 400);
        assert!(estimate_messages(&messages) <= 400);
        assert_eq!(messages.len(), 5);
        assert_eq!(messages[1].content, "question");
        assert_eq!(messages[2].tool_calls.len(), 2);
        assert!(messages[3].content.starts_with("first"));
        assert!(messages[3].content.ends_with("end"));
        assert_eq!(messages[4].content, "ok");
    }

    #[test]
    fn trim_keeps_context_summary() {
        let mut messages = vec![
            Message::system("system"),
            Message::user(format!(
                "{CONTEXT_SUMMARY_PREFIX}\ncompressed history details"
            )),
            Message::user("old user"),
            Message::user("new user"),
        ];
        trim_messages(&mut messages, 35);
        assert!(
            messages
                .iter()
                .any(|message| message.content.contains("compressed history details")),
            "summary must survive trimming: {messages:?}"
        );
        assert_eq!(messages.last().unwrap().content, "new user");
    }

    #[test]
    fn trim_keeps_summary_and_drops_leading_non_user_messages() {
        let mut messages = vec![
            Message::system("system"),
            Message::user(format!("{CONTEXT_SUMMARY_PREFIX}\nsummary")),
            Message::user("old user"),
            Message::assistant("assistant note"),
            Message::user("new user"),
        ];
        trim_messages(&mut messages, 27);
        assert_eq!(messages[0].role, "system");
        assert!(is_context_summary(&messages[1]));
        assert_eq!(messages[2].role, "user");
        assert_eq!(messages[2].content, "new user");
    }

    #[test]
    fn trim_keeps_system_and_newest_user_turn() {
        let mut messages = vec![
            Message::system("system"),
            Message::user("old user"),
            Message::user("new user"),
        ];
        trim_messages(&mut messages, 6);
        assert_eq!(messages[0].role, "system");
        assert!(messages.iter().any(|message| message.content == "new user"));
    }
}
