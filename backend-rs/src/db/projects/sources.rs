use super::*;
use crate::services::{context_refs, redact::redact};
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
fn personal_text(input: &str) -> String {
    let source = context_refs::original(input);
    let text = source
        .split("\n\nAttached files:\n")
        .next()
        .unwrap_or_default();
    clean(text.split("[[CONTEXT ").next().unwrap_or_default())
}

async fn private_messages(
    conn: &mut SqliteConnection,
    user: &str,
    cid: &str,
    seq: Option<i64>,
) -> ApiResult<Vec<(i64, String, String)>> {
    let rows=sqlx::query_as(
        "SELECT m.seq,m.role,m.content FROM messages m JOIN conversations c ON m.conversation_id=c.id
        JOIN turns t ON t.id=m.turn_id AND t.conversation_id=c.id AND t.status='completed' AND t.user_id=c.user_id
        WHERE c.id=? AND c.user_id=? AND c.archived_at IS NULL AND m.role IN ('user','assistant')
        AND (m.tool_calls_json IS NULL OR m.tool_calls_json='[]') AND m.draft_content IS NULL AND m.content<>''
        AND length(m.content)<=65536 AND (? IS NULL OR m.seq=?) ORDER BY m.seq DESC LIMIT 80")
        .bind(cid).bind(user).bind(seq).bind(seq).fetch_all(conn).await?;
    Ok(rows)
}
async fn writer(conn: &mut SqliteConnection, c: &Config, d: &Device, p: &str) -> ApiResult<()> {
    let a = access(conn, c, d, p, false).await?;
    if !a.enabled(c, &d.user_id) {
        return Err(denied());
    }
    a.writer()
}
pub async fn choices(
    pool: &SqlitePool,
    c: &Config,
    d: &Device,
    p: &str,
    cid: &str,
) -> ApiResult<Vec<ProjectChoice>> {
    let mut tx = pool.begin().await?;
    writer(&mut tx, c, d, p).await?;
    let rows = private_messages(&mut tx, &d.user_id, cid, None).await?;
    tx.commit().await?;
    Ok(rows
        .into_iter()
        .filter_map(|(seq, author, content)| {
            let text = personal_text(&content);
            (!text.is_empty() && text.chars().count() <= 16000).then(|| ProjectChoice {
                seq,
                author,
                summary: text.chars().take(72).collect(),
            })
        })
        .collect())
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
    let preview = prepare(&mut tx, d, p, selection).await?;
    tx.commit().await?;
    Ok(preview)
}
pub(super) async fn prepare(
    conn: &mut SqliteConnection,
    d: &Device,
    p: &str,
    s: &ProjectSelection,
) -> ApiResult<ProjectPreview> {
    let (kind, title, text) = match (&s.conversation_id, s.seq, &s.file_name, &s.file_text) {
        (Some(cid), Some(seq), None, None) => {
            let (_, role, content) = private_messages(conn, &d.user_id, cid, Some(seq))
                .await?
                .pop()
                .ok_or_else(missing)?;
            let title = if role == "user" {
                "私聊摘录 · 我的消息"
            } else {
                "私聊摘录 · 助手回复"
            };
            ("excerpt", title.into(), personal_text(&content))
        }
        (None, None, Some(name), Some(body))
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
            return Err(bad(
                "请选择一条私聊消息或 UTF-8 文本文件（TXT、Markdown、CSV）",
            ));
        }
    };
    if text.is_empty() || text.chars().count() > 16000 {
        return Err(bad("请选择 1 至 16000 字的内容"));
    }
    let binding = serde_json::json!([
        p,
        d.user_id,
        d.id,
        kind,
        title,
        text,
        s.conversation_id,
        s.seq
    ]);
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
    fn source_strips_references_and_secret_fields() {
        let x = personal_text(
            "正文\n密码：alice-private\n\"token\": \"abcdef\"\nhttp://user:pass@host/path\nhttps://host/?q=hidden\n\nAttached files:\n- personal.txt",
        );
        for raw in [
            "alice-private",
            "abcdef",
            "user:pass",
            "hidden",
            "personal.txt",
        ] {
            assert!(!x.contains(raw));
        }
        assert!(x.contains("正文"));
    }
}
