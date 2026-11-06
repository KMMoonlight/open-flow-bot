//! 工具声明表：`name` / schema JSON / 暴露条件 / 是否允许 execute_code 桥调用。
//!
//! 改造前这三件事分散在三处——`schemas()` 里的 726 行 `json!`、`EXECUTE_CODE_TOOLS`
//! 常量、`schemas()` 里的 `if browser_enabled` 分支——加一个工具要改三个地方，漏一处
//! 就出现"模型看得见但桥调不了"或反之。现在只有这一份表。
//!
//! schema 本身是 `include_str!` 进来的 JSON 文件（`schema/<tool>.json`），来自改造前
//! 代码的一次性快照，因此与线上输出逐字节一致；`tests/schema_snapshot.rs` 守着这条。

/// 工具何时出现在 schema 列表里。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Exposure {
    /// 无条件暴露。
    Always,
    /// 仅在 `BROWSER_ENABLED` 打开时暴露（浏览器 sidecar 才可用）。
    BrowserEnabled,
    /// 仅在开了渐进式披露（`TOOL_SEARCH_ENABLED`）且确实有 MCP 工具时暴露。
    McpDeferred,
}

pub(super) struct ToolSpec {
    pub name: &'static str,
    /// 完整的 `{"type":"function","function":{…}}` 元素。
    pub schema: &'static str,
    pub exposure: Exposure,
    /// 是否允许从 `execute_code` 的 Python 桥调用（原来的 `EXECUTE_CODE_TOOLS`）。
    ///
    /// 桥内调用 shell 是为了与终端工具对齐，但它仍是前台执行、仍受 hardline 与
    /// deny 名单筛查、仍会走 `pre_command` 钩子。`process` / `browser` / MCP /
    /// `subagent` 这类交互式或对外可见的工具不开放，避免脚本启动的生命周期超出
    /// 那次已批准的调用。
    pub bridge: bool,
}

/// 顺序即模型看到的顺序，改动会改变快照。
pub(super) const TOOL_SPECS: &[ToolSpec] = &[
    ToolSpec {
        name: "shell",
        schema: include_str!("schema/shell.json"),
        exposure: Exposure::Always,
        bridge: true,
    },
    ToolSpec {
        name: "process",
        schema: include_str!("schema/process.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "execute_code",
        schema: include_str!("schema/execute_code.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "read_file",
        schema: include_str!("schema/read_file.json"),
        exposure: Exposure::Always,
        bridge: true,
    },
    ToolSpec {
        name: "write_file",
        schema: include_str!("schema/write_file.json"),
        exposure: Exposure::Always,
        bridge: true,
    },
    ToolSpec {
        name: "patch",
        schema: include_str!("schema/patch.json"),
        exposure: Exposure::Always,
        bridge: true,
    },
    ToolSpec {
        name: "delete_file",
        schema: include_str!("schema/delete_file.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "move_file",
        schema: include_str!("schema/move_file.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "make_dir",
        schema: include_str!("schema/make_dir.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "send_file",
        schema: include_str!("schema/send_file.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "view_image",
        schema: include_str!("schema/view_image.json"),
        exposure: Exposure::Always,
        bridge: true,
    },
    ToolSpec {
        name: "vision_analyze",
        schema: include_str!("schema/vision_analyze.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "image_generate",
        schema: include_str!("schema/image_generate.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "video_analyze",
        schema: include_str!("schema/video_analyze.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "video_generate",
        schema: include_str!("schema/video_generate.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "list_dir",
        schema: include_str!("schema/list_dir.json"),
        exposure: Exposure::Always,
        bridge: true,
    },
    ToolSpec {
        name: "session_search",
        schema: include_str!("schema/session_search.json"),
        exposure: Exposure::Always,
        bridge: true,
    },
    ToolSpec {
        name: "grep",
        schema: include_str!("schema/grep.json"),
        exposure: Exposure::Always,
        bridge: true,
    },
    ToolSpec {
        name: "glob",
        schema: include_str!("schema/glob.json"),
        exposure: Exposure::Always,
        bridge: true,
    },
    ToolSpec {
        name: "web_search",
        schema: include_str!("schema/web_search.json"),
        exposure: Exposure::Always,
        bridge: true,
    },
    ToolSpec {
        name: "web_extract",
        schema: include_str!("schema/web_extract.json"),
        exposure: Exposure::Always,
        bridge: true,
    },
    ToolSpec {
        name: "skills_list",
        schema: include_str!("schema/skills_list.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "skill_view",
        schema: include_str!("schema/skill_view.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "skill_manage",
        schema: include_str!("schema/skill_manage.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "manage_connections",
        schema: include_str!("schema/manage_connections.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "manage_catalog",
        schema: include_str!("schema/manage_catalog.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "cronjob",
        schema: include_str!("schema/cronjob.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "subagent",
        schema: include_str!("schema/subagent.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "subagent_status",
        schema: include_str!("schema/subagent_status.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "memory",
        schema: include_str!("schema/memory.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "todo",
        schema: include_str!("schema/todo.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "goal",
        schema: include_str!("schema/goal.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "ask_user",
        schema: include_str!("schema/ask_user.json"),
        exposure: Exposure::Always,
        bridge: false,
    },
    ToolSpec {
        name: "browser",
        schema: include_str!("schema/browser.json"),
        exposure: Exposure::BrowserEnabled,
        bridge: false,
    },
    ToolSpec {
        name: "tool_search",
        schema: include_str!("schema/tool_search.json"),
        exposure: Exposure::McpDeferred,
        bridge: false,
    },
    ToolSpec {
        name: "tool_describe",
        schema: include_str!("schema/tool_describe.json"),
        exposure: Exposure::McpDeferred,
        bridge: false,
    },
    ToolSpec {
        name: "tool_call",
        schema: include_str!("schema/tool_call.json"),
        exposure: Exposure::McpDeferred,
        bridge: false,
    },
];

impl ToolSpec {
    /// 解析好的 schema 元素。JSON 是常量且由快照测试守望，解析失败属于构建错误。
    pub(super) fn value(&self) -> serde_json::Value {
        serde_json::from_str(self.schema)
            .unwrap_or_else(|error| panic!("工具 {} 的 schema 不是合法 JSON: {error}", self.name))
    }
}

/// `execute_code` 桥的工具白名单。由 `TOOL_SPECS` 派生，不再单独维护一份名单。
pub(super) fn bridge_allowed(name: &str) -> bool {
    TOOL_SPECS
        .iter()
        .any(|spec| spec.name == name && spec.bridge)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `execute_code` 桥的白名单必须与改造前那份 `EXECUTE_CODE_TOOLS` 一致。
    ///
    /// 现在它由声明表派生，这条测试是"派生结果没跑偏"的锚点。比的是**集合**
    /// 而不是顺序：白名单只用于 `contains` 判断，顺序没有语义（顺序来自声明表，
    /// 那是有意义的工具排列顺序，两者不该互相绑架）。
    #[test]
    fn bridge_allowlist_matches_the_legacy_list() {
        let mut bridge: Vec<&str> = TOOL_SPECS
            .iter()
            .filter(|spec| spec.bridge)
            .map(|spec| spec.name)
            .collect();
        bridge.sort_unstable();
        assert_eq!(
            bridge,
            vec![
                "glob",
                "grep",
                "list_dir",
                "patch",
                "read_file",
                "session_search",
                "shell",
                "view_image",
                "web_extract",
                "web_search",
                "write_file",
            ]
        );
    }

    /// `include_str!` 的路径与条目名必须对得上：把 `shell.json` 挂到 `process` 上
    /// 编译一样过，只有比对 `function.name` 才看得出来。
    #[test]
    fn every_schema_declares_its_own_name() {
        for spec in TOOL_SPECS {
            let value = spec.value();
            let name = value
                .pointer("/function/name")
                .and_then(|name| name.as_str())
                .unwrap_or_default();
            assert_eq!(name, spec.name, "schema 与条目名不一致");
            assert_eq!(
                value.get("type").and_then(|kind| kind.as_str()),
                Some("function"),
                "{} 的元素类型必须是 function",
                spec.name
            );
            assert!(
                value.pointer("/function/parameters").is_some(),
                "{} 缺少 parameters",
                spec.name
            );
        }
    }

    /// 声明表里不能有重名（重名会让模型收到两个同名工具）。
    #[test]
    fn tool_names_are_unique() {
        let mut names: Vec<&str> = TOOL_SPECS.iter().map(|spec| spec.name).collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total, "TOOL_SPECS 里有重名工具");
    }

    /// 白名单之外的调用一律不放行（未知工具名、常驻但非桥工具）。
    #[test]
    fn bridge_rejects_names_outside_the_list() {
        assert!(!bridge_allowed("browser"), "浏览器工具不应当能从脚本调用");
        assert!(!bridge_allowed("subagent"));
        assert!(!bridge_allowed("no-such-tool"));
        assert!(bridge_allowed("shell"));
    }

    /// 条件暴露只有两组，各自对应一个开关：
    /// - `BrowserEnabled` → `BROWSER_ENABLED`，只有 browser；
    /// - `McpDeferred` → `TOOL_SEARCH_ENABLED` 且确有 MCP 工具，只有桥接三件套。
    ///
    /// 多挂一个工具就意味着多一处"开关打开才有"的隐式行为，所以把清单钉死。
    #[test]
    fn conditional_exposure_is_limited_to_known_switches() {
        let browser: Vec<&str> = TOOL_SPECS
            .iter()
            .filter(|spec| spec.exposure == Exposure::BrowserEnabled)
            .map(|spec| spec.name)
            .collect();
        assert_eq!(browser, vec!["browser"]);

        let deferred: Vec<&str> = TOOL_SPECS
            .iter()
            .filter(|spec| spec.exposure == Exposure::McpDeferred)
            .map(|spec| spec.name)
            .collect();
        assert_eq!(deferred, vec!["tool_search", "tool_describe", "tool_call"]);
    }
}
