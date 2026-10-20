use std::sync::LazyLock;

use regex::Regex;

static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?i)bearer\s+[a-z0-9._\-]{12,}",
        r"\bsk-[a-zA-Z0-9_\-]{16,}\b",
        r"\bAKIA[0-9A-Z]{16}\b",
        r"\bgh[pousr]_[A-Za-z0-9]{20,}\b",
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
    ]
    .into_iter()
    .map(|pattern| Regex::new(pattern).expect("valid redaction regex"))
    .collect()
});

static SECRET_VALUES: LazyLock<Vec<String>> = LazyLock::new(|| {
    ["OPENAI_API_KEY", "EXECUTOR_TOKEN", "BROWSER_TOKEN"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .filter(|value| value.len() >= 8)
        .collect()
});

pub fn redact(text: &str) -> String {
    let mut output = text.to_string();
    for secret in SECRET_VALUES.iter() {
        output = output.replace(secret, "[REDACTED]");
    }
    for pattern in PATTERNS.iter() {
        output = pattern.replace_all(&output, "[REDACTED]").into_owned();
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_common_secret_shapes() {
        let text = "key sk-1234567890abcdefghij and Bearer abcdefghijklmnop";
        let output = redact(text);
        assert!(!output.contains("sk-1234567890abcdefghij"));
        assert!(!output.contains("abcdefghijklmnop"));
        assert!(output.contains("[REDACTED]"));
    }
}
