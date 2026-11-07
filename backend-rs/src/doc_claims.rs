//! 文档里的数字 vs 代码里的常量。
//!
//! `docs/reference.md` 写了不少具体阈值（上下文引用上限、embedding 输入上限、插件配额…）。
//! 这些数字**改代码时不会有人想起来改文档**，而读文档的人也不会怀疑。这个模块把能机械
//! 核对的部分钉住：文档说多少，常量就必须是多少。
//!
//! 只放 `#[cfg(test)]`，运行期不参与编译。

#[cfg(test)]
mod tests {
    /// 从 `docs/reference.md` 里取"数字 + 紧跟的单位/描述"，核对等于期望值。
    ///
    /// 写法刻意朴素（字符串定位 + 往回取数字），因为这里要守的是**文档文本本身**；
    /// 用正则反而容易在文档改措辞时给出误导性的失败信息。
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
        // "最多 10 个（单条 20k 字符、总计 60k）"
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
        // "每插件最多 16 个钩子、32 个工具，最多加载 32 个插件，全局插件工具最多 128 个"
        assert_eq!(crate::services::plugins::MAX_HOOKS_PER_PLUGIN, 16);
        assert_eq!(crate::services::plugins::MAX_TOOLS_PER_PLUGIN, 32);
        assert_eq!(crate::services::plugins::MAX_PLUGINS, 32);
        assert_eq!(crate::services::plugins::MAX_TOOLS_TOTAL, 128);
        assert_doc_says(" 个钩子、32 个工具", 16);
        assert_doc_says(" 个插件，全局插件工具最多 128 个", 32);
    }

    #[test]
    fn replay_window_matches_the_docs() {
        // "内存重放超过 200 条"
        assert_eq!(crate::routes::ws::REPLAY_LIMIT, 200);
        assert_doc_says(" 条，客户端应先调用", 200);
    }

    #[test]
    fn subagent_defaults_match_the_docs() {
        // "tasks 批量并发委派（最多 10 个）"
        let config = crate::config::Config::build(std::env::temp_dir()).expect("config builds");
        assert_eq!(config.max_subagent_runs_per_turn, 10);
        assert_doc_says(" 个）", 10);
        assert_doc_says(" 个并发 active turn", 4);
    }
}
