#[derive(Clone)]
pub(crate) struct Reasoning {
    pub levels: Vec<&'static str>,
    pub default: Option<&'static str>,
}

const STANDARD: &[&str] = &["low", "medium", "high"];
const OPTIONAL: &[&str] = &["none", "low", "medium", "high"];
const MINIMAL: &[&str] = &["minimal", "low", "medium", "high"];
const EXTENDED: &[&str] = &["low", "medium", "high", "xhigh"];
const DEEPSEEK: &[&str] = &["none", "low", "high", "max"];

pub(super) fn name(model: &str) -> &str {
    let id = model.trim().rsplit('/').next().unwrap_or_default();
    if let Some((base, date)) = id.rsplit_once('-') {
        if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) {
            return base;
        }
    }
    if let Some(date) = id.get(id.len().saturating_sub(11)..) {
        if date.len() == 11
            && date.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 0 | 5 | 8) {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            })
        {
            return &id[..id.len() - 11];
        }
    }
    id
}

pub(crate) fn deepseek(model: &str) -> bool {
    matches!(
        name(model),
        "deepseek-flash" | "deepseek-v4-flash" | "deepseek-v4-flash-vision-exp" | "deepseek-v4-pro"
    )
}

pub(crate) fn adaptive_claude(model: &str) -> bool {
    matches!(
        name(model),
        "claude-opus-4-6"
            | "claude-sonnet-4-6"
            | "claude-opus-4-7"
            | "claude-opus-4-8"
            | "claude-fable-5"
            | "claude-fable-5-1"
            | "claude-fable-5-2"
            | "claude-opus-5"
            | "claude-opus-5-5"
            | "claude-opus-5-6"
            | "claude-sonnet-5"
            | "claude-sonnet-5-5"
            | "claude-sonnet-5-6"
            | "claude-haiku-5-5"
    )
}

pub(crate) fn canonical<'a>(model: &str, effort: &'a str) -> &'a str {
    if effort == "medium" && (deepseek(model) || name(model) == "gemini-3-pro-preview") {
        return "high";
    }
    effort
}

pub(crate) fn capabilities(protocol: &str, model: &str) -> Reasoning {
    let (levels, default): (&[&str], _) = match (protocol, name(model)) {
        ("chat" | "responses" | "anthropic", id) if deepseek(id) => (DEEPSEEK, Some("high")),
        ("chat" | "responses", id) => match id {
            "o1" | "o3" | "o3-mini" | "o4-mini" | "gpt-5-codex" | "gpt-5.1-codex" => {
                (STANDARD, Some("medium"))
            }
            "gpt-5" | "gpt-5-mini" | "gpt-5-nano" => (MINIMAL, Some("medium")),
            "gpt-5.1" => (OPTIONAL, Some("none")),
            "gpt-5.2" | "gpt-5.4" | "gpt-5.4-mini" | "gpt-5.4-nano" | "gpt-5.5" => (
                &["none", "low", "medium", "high", "xhigh"],
                Some(if id == "gpt-5.5" { "medium" } else { "none" }),
            ),
            "gpt-5.1-codex-max" | "gpt-5.2-codex" | "gpt-5.3-codex" => (EXTENDED, Some("medium")),
            "gpt-6-astra" | "gpt-6.1-sol" | "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.3-astra" => {
                if protocol == "responses" {
                    (&["low", "medium", "high", "xhigh", "max"], Some("medium"))
                } else {
                    (EXTENDED, Some("medium"))
                }
            }
            _ => (&[], None),
        },
        ("gemini", "gemini-3-pro-preview") => (&["low", "high"], Some("high")),
        ("gemini", "gemini-3.1-pro-preview") => (STANDARD, Some("high")),
        ("gemini", "gemini-3-flash-preview") => (MINIMAL, Some("high")),
        ("gemini", "gemini-3.1-flash-lite" | "gemini-3.5-flash-lite") => (MINIMAL, Some("minimal")),
        ("gemini", "gemini-3.6-flash") => (MINIMAL, Some("medium")),
        ("gemini", "gemini-3.8-flash" | "gemini-4-carbon") => (STANDARD, Some("medium")),
        ("gemini", "gemini-4-neon" | "gemini-4-hydrogen") => (EXTENDED, Some("high")),
        ("gemini", "gemini-helium") => {
            (&["minimal", "low", "medium", "high", "xhigh"], Some("high"))
        }
        ("gemini", "gemini-2.5-pro") => (STANDARD, None),
        ("gemini", "gemini-2.5-flash" | "gemini-2.5-flash-lite") => (OPTIONAL, None),
        ("anthropic", "claude-opus-4-6" | "claude-sonnet-4-6") => {
            (&["low", "medium", "high", "max"], Some("high"))
        }
        ("anthropic", id) if adaptive_claude(id) => {
            let default = match id {
                "claude-opus-5-5" | "claude-opus-5-6" | "claude-sonnet-5-6"
                | "claude-haiku-5-5" => "medium",
                _ => "high",
            };
            (&["low", "medium", "high", "xhigh", "max"], Some(default))
        }
        (
            "anthropic",
            "claude-3-7-sonnet" | "claude-sonnet-4" | "claude-opus-4" | "claude-opus-4-1"
            | "claude-sonnet-4-5" | "claude-opus-4-5" | "claude-haiku-4-5",
        ) => (OPTIONAL, None),
        _ => (&[], None),
    };
    Reasoning {
        levels: levels.to_vec(),
        default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasoning_depends_on_protocol_and_model() {
        for id in [
            "deepseek-flash",
            "deepseek/deepseek-v4-flash",
            "deepseek-v4-pro",
        ] {
            let options = capabilities("chat", id);
            assert_eq!(options.levels, ["none", "low", "high", "max"]);
            assert_eq!(options.default, Some("high"));
            assert_eq!(canonical(id, "medium"), "high");
        }
        for id in [
            "deepseek-flash-other",
            "deepseek-chat",
            "gpt-4o-mini",
            "gpt-5-chat-latest",
            "自定义模型",
        ] {
            assert!(capabilities("chat", id).levels.is_empty());
        }
        assert!(capabilities("gemini", "deepseek-flash").levels.is_empty());
        assert_eq!(
            capabilities("gemini", "models/gemini-3-pro-preview").levels,
            ["low", "high"]
        );
        assert_eq!(capabilities("chat", "gpt-5-2025-08-07").levels, MINIMAL);
        assert_eq!(capabilities("responses", "gpt-5.1").levels, OPTIONAL);
        assert_eq!(
            capabilities("anthropic", "claude-sonnet-4-5-20250929").levels,
            OPTIONAL
        );
    }
}
