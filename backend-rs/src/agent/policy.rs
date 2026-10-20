use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

struct Pattern {
    regex: Regex,
    reason: &'static str,
}

static PATTERNS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    [
        (
            r"\brm\s+(-[a-zA-Z]*[rf][a-zA-Z]*\s+)+",
            "recursive or forced delete",
        ),
        (r"\bmkfs(\.[a-z0-9]+)?\b", "format a filesystem"),
        (r"\bdd\s+if=", "raw disk copy"),
        (
            r"\bshutdown\b|\breboot\b|\bpoweroff\b",
            "shut down the machine",
        ),
        (r">\s*/etc/", "overwrite a system config"),
        (
            r"\bcurl\b[^|]*\|\s*(ba)?sh\b",
            "pipe a remote script into a shell",
        ),
        (r":\(\)\s*\{", "fork bomb"),
        (
            r"\bchmod\s+-R\s+777\s+/\s*$",
            "make the root filesystem world-writable",
        ),
        (r"\bkill\s+-9\s+1\b", "kill init"),
        (
            r"\bgit\s+(reset\s+--hard|clean\s+-[a-z]*f)",
            "discard working tree changes",
        ),
    ]
    .into_iter()
    .map(|(regex, reason)| Pattern {
        regex: Regex::new(regex).expect("valid policy regex"),
        reason,
    })
    .collect()
});

pub fn requires_approval(
    tool_name: &str,
    arguments: &Value,
    approval_mode: &str,
    approve_all_shell: bool,
    always_allow: &[String],
) -> (bool, Option<String>) {
    if approval_mode == "off" || tool_name != "shell" {
        return (false, None);
    }
    let command = arguments
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if always_allow
        .iter()
        .any(|item| item.trim() == command.trim())
    {
        return (false, None);
    }
    if approve_all_shell {
        return (
            true,
            Some("approval required for every shell command (APPROVE_ALL_SHELL=1)".into()),
        );
    }
    for pattern in PATTERNS.iter() {
        if pattern.regex.is_match(command) {
            return (true, Some(pattern.reason.to_string()));
        }
    }
    (false, None)
}
