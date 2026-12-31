#[cfg(test)]
mod tests {
    fn doc() -> &'static str {
        include_str!("../../docs/reference.md")
    }

    fn assert_doc_says(marker: &str, expected: usize) {
        let text = doc();
        let at = text
            .find(marker)
            .unwrap_or_else(|| panic!("reference.md 找不到 `{marker}`——措辞变了就同步改这里"));
        let digits: String = text[..at]
            .chars()
            .rev()
            .skip_while(|c| c.is_whitespace())
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        let actual: usize = digits
            .parse()
            .unwrap_or_else(|_| panic!("`{marker}` 前面不是数字（取到 `{digits}`）"));
        assert_eq!(
            actual, expected,
            "reference.md 在 `{marker}` 处写 {actual}，代码里是 {expected}"
        );
    }

    #[test]
    fn context_reference_limits_match_the_docs() {
        assert_doc_says(
            " 个，单条 20k 字符、总计 60k",
            crate::services::context_refs::MAX_REFS,
        );
        assert_eq!(crate::services::context_refs::MAX_REF_CHARS, 20_000);
        assert_eq!(crate::services::context_refs::MAX_TOTAL_CHARS, 60_000);
    }

    #[test]
    fn embedding_input_limits_match_the_docs() {
        assert_eq!(crate::routes::openai::MAX_EMBEDDING_INPUTS, 64);
        assert_eq!(crate::routes::openai::MAX_EMBEDDING_CHARS, 200_000);
    }

    #[test]
    fn plugin_quotas_match_the_docs() {
        assert_eq!(crate::services::plugins::MAX_HOOKS_PER_PLUGIN, 16);
        assert_eq!(crate::services::plugins::MAX_TOOLS_PER_PLUGIN, 32);
        assert_eq!(crate::services::plugins::MAX_PLUGINS, 32);
        assert_eq!(crate::services::plugins::MAX_TOOLS_TOTAL, 128);
        assert_doc_says(" 个钩子、32 个工具", 16);
        assert_doc_says(" 个插件，全局插件工具最多 128 个", 32);
    }

    #[test]
    fn replay_window_matches_the_docs() {
        assert_eq!(crate::routes::ws::REPLAY_LIMIT, 200);
        assert_doc_says(
            " 条，客户端应先调用",
            crate::routes::ws::REPLAY_LIMIT as usize,
        );
    }

    #[test]
    fn queue_limits_match_the_docs() {
        use crate::services::conversation_queue::{MAX_CHARS, MAX_FILES, MAX_ITEMS};
        assert_doc_says(" 条待发消息，每条", MAX_ITEMS);
        assert_doc_says(" 个 Unicode 字符且不能全为空白", MAX_CHARS);
        assert_doc_says(" 个不同的本人文件 ID", MAX_FILES);
    }

    #[test]
    fn subagent_defaults_match_the_docs() {
        let config = crate::config::Config::build(std::env::temp_dir()).expect("config builds");
        assert_eq!(config.max_subagent_runs_per_turn, 10);
        assert_doc_says(" 个）", 10);
        assert_doc_says(" 个并发 active turn", 4);
    }
}
