#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Exposure {
    Always,
    BrowserEnabled,
    McpDeferred,
}

pub(super) struct ToolSpec {
    pub name: &'static str,
    pub schema: &'static str,
    pub exposure: Exposure,
    pub bridge: bool,
}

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
    pub(super) fn value(&self) -> serde_json::Value {
        serde_json::from_str(self.schema)
            .unwrap_or_else(|error| panic!("工具 {} 的 schema 不是合法 JSON: {error}", self.name))
    }
}

pub(super) fn bridge_allowed(name: &str) -> bool {
    TOOL_SPECS
        .iter()
        .any(|spec| spec.name == name && spec.bridge)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn tool_names_are_unique() {
        let mut names: Vec<&str> = TOOL_SPECS.iter().map(|spec| spec.name).collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total, "TOOL_SPECS 里有重名工具");
    }

    #[test]
    fn bridge_rejects_names_outside_the_list() {
        assert!(!bridge_allowed("browser"), "浏览器工具不应当能从脚本调用");
        assert!(!bridge_allowed("subagent"));
        assert!(!bridge_allowed("no-such-tool"));
        assert!(bridge_allowed("shell"));
    }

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
