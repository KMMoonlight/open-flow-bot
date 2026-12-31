use std::collections::HashMap;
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

static CREDENTIAL_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]{1,64}$").unwrap());
static CREDENTIAL_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"凭证「[A-Za-z0-9_.-]{1,64}」").unwrap());

pub(crate) struct Redactor {
    values: Vec<(String, Option<String>)>,
    show_names: bool,
}

impl Redactor {
    pub(crate) fn new(entries: Vec<(String, String)>) -> Self {
        let mut unique = HashMap::new();
        for (value, name) in entries {
            if !value.is_empty() {
                unique
                    .entry(value)
                    .and_modify(|saved: &mut Option<String>| {
                        if saved.as_ref() != Some(&name) {
                            *saved = None;
                        }
                    })
                    .or_insert(Some(name));
            }
        }
        for value in SECRET_VALUES.iter() {
            unique.insert(value.clone(), None);
        }
        let mut values: Vec<_> = unique.into_iter().collect();
        values.sort_by_key(|(value, _)| std::cmp::Reverse(value.len()));
        Self {
            values,
            show_names: false,
        }
    }

    pub(crate) fn for_display(mut self) -> Self {
        self.show_names = true;
        self
    }

    pub(crate) fn external(&self, input: &str) -> String {
        let masked = self.mask(input, false);
        if !masked.contains("凭证「") {
            return masked;
        }
        CREDENTIAL_LABEL
            .replace_all(&masked, "[REDACTED]")
            .into_owned()
    }

    pub(crate) async fn load(
        db: &sqlx::SqlitePool,
        config: &crate::config::Config,
        user: &str,
    ) -> Result<Self, String> {
        super::secrets::SecretStore::new(
            db.clone(),
            config.secrets_key.as_deref(),
            config.secrets_key_previous.as_deref(),
        )
        .redactor(user)
        .await
        .map_err(|_| "凭证核对失败，请检查凭证服务后重试。".into())
    }

    pub(crate) fn text(&self, input: &str) -> String {
        self.mask(input, self.show_names)
    }

    fn mask(&self, input: &str, show_names: bool) -> String {
        if !self.values.iter().any(|(secret, _)| input.contains(secret)) {
            return input.to_owned();
        }
        self.scan(input, false, show_names).0
    }

    fn scan(&self, input: &str, streaming: bool, show_names: bool) -> (String, usize) {
        let mut ready = String::new();
        let mut consumed = 0;
        while consumed < input.len() {
            let rest = &input[consumed..];
            let candidate = self
                .values
                .iter()
                .find(|(s, _)| rest.starts_with(s.as_str()) || (streaming && s.starts_with(rest)));
            if let Some((secret, name)) = candidate {
                if secret.len() > rest.len() {
                    break;
                }
                if show_names
                    && let Some(name) = name
                    && self.safe_name(name)
                {
                    ready.push_str("凭证「");
                    ready.push_str(name);
                    ready.push('」');
                } else {
                    ready.push_str("[REDACTED]");
                }
                consumed += secret.len();
            } else {
                let ch = rest.chars().next().unwrap();
                ready.push(ch);
                consumed += ch.len_utf8();
            }
        }
        (ready, consumed)
    }

    fn safe_name(&self, name: &str) -> bool {
        CREDENTIAL_NAME.is_match(name)
            && !name.starts_with(super::browser_credentials::SECRET_PREFIX)
            && !self.values.iter().any(|(value, _)| name.contains(value))
            && !PATTERNS.iter().any(|pattern| pattern.is_match(name))
    }

    pub(crate) fn clean(&self, value: &mut serde_json::Value) {
        Self::walk(value, &|s| self.mask(s, false));
    }

    pub(crate) fn clean_external(&self, value: &mut serde_json::Value) {
        Self::walk(value, &|s| self.external(s));
    }

    fn walk(value: &mut serde_json::Value, scrub: &impl Fn(&str) -> String) {
        use serde_json::Value;
        match value {
            Value::String(s) => *s = scrub(s),
            Value::Array(entries) => entries.iter_mut().for_each(|v| Self::walk(v, scrub)),
            Value::Object(fields) => fields.values_mut().for_each(|v| Self::walk(v, scrub)),
            _ => {}
        }
    }

    pub(crate) fn plain(&self, input: &str) -> String {
        redact(&self.text(input))
    }

    pub(crate) fn output(&self, input: &str) -> String {
        if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(input) {
            self.clean_output(&mut value);
            value.to_string()
        } else {
            self.plain(input)
        }
    }

    pub(crate) fn clean_output(&self, value: &mut serde_json::Value) {
        use serde_json::Value;
        match value {
            Value::String(s) => *s = self.plain(s),
            Value::Array(entries) => entries.iter_mut().for_each(|v| self.clean_output(v)),
            Value::Object(fields) => {
                for (key, mut v) in std::mem::take(fields) {
                    self.clean_output(&mut v);
                    fields.insert(self.plain(&key), v);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn finish_stream(&self, pending: &str) -> String {
        self.scan(pending, false, true).0
    }

    pub(crate) fn stream(&self, pending: &mut String, chunk: &str) -> String {
        pending.push_str(chunk);
        if self.values.is_empty() {
            return std::mem::take(pending);
        }
        let (ready, consumed) = self.scan(pending, true, true);
        pending.drain(..consumed);
        ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_split_credentials_and_preserves_json() {
        let guard = Redactor::new(vec![
            ("凭证XYZ".into(), "docs".into()),
            ("ABC".into(), "build".into()),
            ("ABCD".into(), "deploy".into()),
            ("key\"123".into(), "config".into()),
        ]);
        let mut pending = String::new();
        let mut out = String::new();
        for chunk in ["内容凭", "证X", "YZ AB", "C", "D 好"] {
            out += &guard.stream(&mut pending, chunk);
        }
        out += &guard.finish_stream(&pending);
        assert_eq!(out, "内容凭证「docs」 凭证「deploy」 好");
        let value: serde_json::Value = serde_json::from_str(
            &guard.output(r#"{"stdout":"key\"123","stderr":"凭证XYZ","ok":true}"#),
        )
        .unwrap();
        assert_eq!(value["stdout"], "[REDACTED]");
        assert_eq!(value["stderr"], "[REDACTED]");
        assert_eq!(value["ok"], true);
        assert_eq!(
            guard.output(r#"{"key\"123":"凭证XYZ"}"#),
            r#"{"[REDACTED]":"[REDACTED]"}"#
        );
        let formatted = r#"{
  "i": 1
}"#;
        assert_eq!(guard.plain(formatted), formatted);
    }

    #[test]
    fn names_are_scoped_to_display_and_ambiguous_values_stay_hidden() {
        let guard = Redactor::new(vec![
            ("shared-token".into(), "one".into()),
            ("shared-token".into(), "two".into()),
            ("safe-value".into(), "repo.key".into()),
            ("other-value".into(), "prefix-safe-value".into()),
            ("password".into(), "browser_credential.example.org".into()),
            ("hook-key".into(), "hook:internal".into()),
            ("bad-name".into(), "sk-1234567890abcdefghij".into()),
            ("same-value".into(), "same-value".into()),
        ]);
        assert_eq!(guard.text("safe-value"), "[REDACTED]");
        assert_eq!(guard.external("凭证「repo.key」"), "[REDACTED]");
        let display = guard.for_display();
        assert_eq!(
            display.external("safe-value 凭证「repo.key」"),
            "[REDACTED] [REDACTED]"
        );
        let mut snapshot = serde_json::json!({"command":"safe-value"});
        display.clean(&mut snapshot);
        assert_eq!(snapshot["command"], "[REDACTED]");
        for secret in [
            "shared-token",
            "other-value",
            "password",
            "hook-key",
            "bad-name",
            "same-value",
        ] {
            assert_eq!(display.text(secret), "[REDACTED]");
        }
        assert_eq!(
            display.output(r#"{"stdout":"safe-value"}"#),
            r#"{"stdout":"凭证「repo.key」"}"#
        );
    }

    #[test]
    fn a_shorter_match_at_end_of_stream_keeps_its_own_name() {
        let guard = Redactor::new(vec![
            ("ABC".into(), "short".into()),
            ("ABCD".into(), "long".into()),
        ]);
        let mut pending = String::new();
        assert_eq!(guard.stream(&mut pending, "ABC"), "");
        assert_eq!(guard.finish_stream(&pending), "凭证「short」");
    }

    #[test]
    fn redacts_common_secret_shapes() {
        let text = "key sk-1234567890abcdefghij and Bearer abcdefghijklmnop";
        let output = redact(text);
        assert!(!output.contains("sk-1234567890abcdefghij"));
        assert!(!output.contains("abcdefghijklmnop"));
        assert!(output.contains("[REDACTED]"));
    }
}
