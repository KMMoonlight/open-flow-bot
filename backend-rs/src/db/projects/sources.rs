use super::*;
use crate::services::redact::redact;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

static FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?im)["']?(?:password|passwd|authorization|cookie|(?:access[_ -]?|refresh[_ -]?|auth[_ -]?)?token|api[_ -]?key|secret|密码|口令|密钥|令牌|凭证)["']?\s*(?:[=:：]|为|\s)\s*[^\r\n]+"#
).expect("valid secret field")
});
static URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)https?://(?:[^\s/]+@|[^\s?]*\?)[^\s]+").expect("valid link"));
pub(super) fn clean(input: &str) -> String {
    let redacted = redact(input);
    let plain = FIELD.replace_all(&redacted, "[已隐藏凭证]");
    URL.replace_all(&plain, "[已隐藏私有链接]")
        .trim()
        .to_string()
}
async fn writer(conn: &mut SqliteConnection, c: &Config, d: &Device, p: &str) -> ApiResult<()> {
    let a = access(conn, c, d, p, false).await?;
    if !a.enabled(c, &d.user_id) {
        return Err(denied());
    }
    a.writer()
}
pub async fn preview(
    pool: &SqlitePool,
    c: &Config,
    d: &Device,
    p: &str,
    selection: &ProjectSelection,
) -> ApiResult<ProjectPreview> {
    let mut tx = pool.begin().await?;
    writer(&mut tx, c, d, p).await?;
    let preview = prepare(d, p, selection)?;
    tx.commit().await?;
    Ok(preview)
}
pub(super) fn prepare(d: &Device, p: &str, s: &ProjectSelection) -> ApiResult<ProjectPreview> {
    let (kind, title, text) = match (&s.file_name, &s.file_text) {
        (Some(name), Some(body))
            if name.chars().count() <= 90
                && !name.contains(['/', '\\'])
                && !name.contains(char::is_control)
                && matches!(name.to_ascii_lowercase().rsplit_once('.'),Some((stem,"txt"|"md"|"csv")) if !stem.is_empty())
                && body.len() <= 65536
                && !body.contains(['\0', '\u{fffd}']) =>
        {
            ("file", clean(name), clean(body))
        }
        _ => {
            return Err(bad("请选择UTF-8 文本文件（TXT、Markdown、CSV）"));
        }
    };
    if text.is_empty() || text.chars().count() > 16000 {
        return Err(bad("请选择 1 至 16000 字的内容"));
    }
    let binding = serde_json::json!([p, d.user_id, d.id, kind, title, text]);
    let digest = format!("{:x}", Sha256::digest(binding.to_string()));
    Ok(ProjectPreview {
        kind: kind.into(),
        title,
        text,
        digest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_strips_private_links_and_secret_fields() {
        let x = clean(
            "正文\n密码：alice-private\n\"token\": \"abcdef\"\nhttp://user:pass@host/path\nhttps://host/?q=hidden",
        );
        for raw in ["alice-private", "abcdef", "user:pass", "hidden"] {
            assert!(!x.contains(raw));
        }
        assert!(x.contains("正文"));
    }
}
