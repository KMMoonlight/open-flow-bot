use crate::agent::types::Message;

/// Synthetic user message that carries the compressed-history summary. It is
/// part of the conversation history, not the system prompt, and must survive
/// trimming because it is the only record of messages that were compressed
/// away.
pub const CONTEXT_SUMMARY_PREFIX: &str = "## Earlier conversation summary";

fn is_context_summary(message: &Message) -> bool {
    message.role == "user" && message.content.starts_with(CONTEXT_SUMMARY_PREFIX)
}

/// Rough token estimate: ~4 ASCII characters per token, one token per
/// non-ASCII character (CJK, emoji, etc.), plus a small per-message overhead.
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
            estimate(&message.content) + calls + images + 4
        })
        .sum()
}

/// Shrink old tool results before dropping whole turns. The newest tool
/// results stay intact; older ones keep a short head plus a marker so the
/// model still knows what happened without paying for the full output.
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

/// Keep the system prompt, the compressed-history summary and the newest
/// messages, dropping whole turns from the front so tool calls never become
/// orphaned.
pub fn trim_messages(messages: &mut Vec<Message>, max_tokens: i64) {
    if max_tokens <= 0 || messages.len() <= 1 {
        return;
    }
    while estimate_messages(messages) > max_tokens && messages.len() > 2 {
        let Some(index) = (1..messages.len()).find(|index| !is_context_summary(&messages[*index]))
        else {
            break;
        };
        messages.remove(index);
        // Remove any now-leading assistant/tool messages so trimming never
        // leaves an orphaned tool result at the front of the history. The
        // pinned summary may legitimately be the first user message.
        let start = if messages.get(1).is_some_and(is_context_summary) {
            2
        } else {
            1
        };
        while messages.len() > start && messages[start].role != "user" {
            messages.remove(start);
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
