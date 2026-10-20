use axum::Json;
use axum::extract::{Query, State};
use chrono::{NaiveDate, SecondsFormat, TimeZone, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Digest;
use sqlx::{FromRow, QueryBuilder, Sqlite};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::memories::cosine;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct SearchQuery {
    q: String,
    #[serde(default = "default_limit")]
    limit: i64,
    bot_id: Option<String>,
    conversation_id: Option<String>,
    role: Option<String>,
    since: Option<String>,
    until: Option<String>,
    mode: Option<String>,
}

#[derive(Deserialize)]
pub struct IndexQuery {
    limit: Option<i64>,
}

fn default_limit() -> i64 {
    30
}

#[derive(FromRow)]
struct HitRow {
    seq: i64,
    conversation_id: String,
    conversation_title: String,
    role: String,
    snippet: String,
    created_at: String,
}

struct Filters {
    bot_id: Option<String>,
    conversation_id: Option<String>,
    role: Option<String>,
    since: Option<String>,
    until: Option<String>,
}

pub async fn search(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let q = query.q.trim();
    if q.chars().count() < 2 {
        return Err(ApiError::BadRequest(
            "query must be at least 2 characters".into(),
        ));
    }
    let limit = query.limit.clamp(1, 100);
    let role = match query.role.as_deref() {
        None => None,
        Some(role @ ("user" | "assistant" | "tool" | "system")) => Some(role.to_string()),
        Some(_) => {
            return Err(ApiError::BadRequest(
                "role must be one of user, assistant, tool, system".into(),
            ));
        }
    };
    let filters = Filters {
        bot_id: query.bot_id,
        conversation_id: query.conversation_id,
        role,
        since: query
            .since
            .as_deref()
            .map(|value| normalize_time(value, false))
            .transpose()?,
        until: query
            .until
            .as_deref()
            .map(|value| normalize_time(value, true))
            .transpose()?,
    };
    let requested_mode = query.mode.as_deref().unwrap_or("keyword");
    if !["keyword", "semantic", "hybrid"].contains(&requested_mode) {
        return Err(ApiError::BadRequest(
            "mode must be keyword, semantic or hybrid".into(),
        ));
    }

    let mut rows = vec![];
    let mut mode = "keyword";
    if requested_mode != "keyword" {
        if let Ok(semantic) = semantic_search(&state, &device.user_id, q, limit, &filters).await {
            if !semantic.is_empty() {
                rows = semantic;
                mode = "semantic";
            }
        }
    }
    if rows.is_empty() {
        rows = keyword_search(&state, &device.user_id, q, limit, &filters).await?;
        mode = "keyword";
    } else if requested_mode == "hybrid" {
        if let Ok(keyword) = keyword_search(&state, &device.user_id, q, limit, &filters).await {
            for row in keyword {
                if rows.len() >= (limit as usize).max(1) {
                    break;
                }
                if !rows.iter().any(|item| item.seq == row.seq) {
                    rows.push(row);
                }
            }
        }
        mode = "hybrid";
    }
    let hits: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "seq": row.seq,
                "conversation_id": row.conversation_id,
                "conversation_title": row.conversation_title,
                "role": row.role,
                "snippet": row.snippet,
                "created_at": row.created_at,
            })
        })
        .collect();
    Ok(Json(json!({"query": q, "mode": mode, "hits": hits})))
}

async fn keyword_search(
    state: &AppState,
    user_id: &str,
    q: &str,
    limit: i64,
    filters: &Filters,
) -> Result<Vec<HitRow>, sqlx::Error> {
    // unicode61 keeps a whole CJK run as one token. Use the trigram index for
    // a whitespace-free CJK query of at least three characters so substrings
    // such as 中文检索 match in the middle of a sentence.
    if trigram_candidate(q) {
        if let Ok(rows) = search_fts_trigram(state, user_id, q, limit, filters).await {
            if !rows.is_empty() {
                return Ok(rows);
            }
        }
    }
    match search_fts(state, user_id, q, limit, filters).await {
        Ok(rows) if !rows.is_empty() => Ok(rows),
        _ => search_like(state, user_id, q, limit, filters).await,
    }
}

async fn search_fts_trigram(
    state: &AppState,
    user_id: &str,
    q: &str,
    limit: i64,
    filters: &Filters,
) -> Result<Vec<HitRow>, sqlx::Error> {
    let Some(query) = trigram_query(q) else {
        return Ok(vec![]);
    };
    let mut builder = QueryBuilder::<Sqlite>::new(
        "SELECT m.seq, m.conversation_id, c.title AS conversation_title, m.role, \
                snippet(messages_fts_trigram, 0, '', '', '…', 24) AS snippet, m.created_at \
         FROM messages_fts_trigram \
         JOIN messages m ON m.seq = messages_fts_trigram.rowid \
         JOIN conversations c ON c.id = m.conversation_id \
         WHERE messages_fts_trigram MATCH ",
    );
    builder.push_bind(query);
    builder.push(" AND m.draft_content IS NULL AND c.user_id = ");
    builder.push_bind(user_id);
    apply_filters(&mut builder, filters);
    builder.push(" ORDER BY bm25(messages_fts_trigram) LIMIT ");
    builder.push_bind(limit);
    builder
        .build_query_as::<HitRow>()
        .fetch_all(&state.db)
        .await
}

async fn semantic_search(
    state: &AppState,
    user_id: &str,
    q: &str,
    limit: i64,
    filters: &Filters,
) -> Result<Vec<HitRow>, String> {
    let query_vector = state.memories.embed(q).await?;
    let mut builder = QueryBuilder::<Sqlite>::new(
        "SELECT m.seq, m.conversation_id, c.title AS conversation_title, m.role, \
                m.content AS snippet, m.created_at, e.embedding_json \
         FROM message_embeddings e \
         JOIN messages m ON m.seq = e.message_seq \
         JOIN conversations c ON c.id = m.conversation_id \
         WHERE c.user_id = ",
    );
    builder.push_bind(user_id);
    builder.push(" AND e.model = ");
    builder.push_bind(state.config.embedding_model.clone());
    apply_filters(&mut builder, filters);
    builder.push(" ORDER BY m.seq DESC LIMIT 2000");
    #[derive(FromRow)]
    struct SemanticRow {
        seq: i64,
        conversation_id: String,
        conversation_title: String,
        role: String,
        snippet: String,
        created_at: String,
        embedding_json: String,
    }
    let rows: Vec<SemanticRow> = builder
        .build_query_as()
        .fetch_all(&state.db)
        .await
        .map_err(|error| error.to_string())?;
    let mut scored: Vec<(f32, HitRow)> = rows
        .into_iter()
        .filter_map(|row| {
            let vector: Vec<f32> = serde_json::from_str(&row.embedding_json).ok()?;
            let score = cosine(&query_vector, &vector);
            Some((
                score,
                HitRow {
                    seq: row.seq,
                    conversation_id: row.conversation_id,
                    conversation_title: row.conversation_title,
                    role: row.role,
                    snippet: row.snippet.chars().take(1_000).collect(),
                    created_at: row.created_at,
                },
            ))
        })
        .filter(|(score, _)| *score > 0.15)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(scored
        .into_iter()
        .take(limit as usize)
        .map(|(_, row)| row)
        .collect())
}

pub async fn index(
    State(state): State<AppState>,
    Query(query): Query<IndexQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    if state.config.openai_api_key.is_none() {
        return Err(ApiError::BadRequest(
            "embeddings require OPENAI_API_KEY (or an OpenAI-compatible endpoint)".into(),
        ));
    }
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let rows: Vec<(i64, String, String, String, String)> = sqlx::query_as(
        "SELECT m.seq, m.content, c.bot_id, c.id, c.user_id FROM messages m \
         JOIN conversations c ON c.id = m.conversation_id \
         WHERE c.user_id = ? AND m.role IN ('user','assistant') AND m.draft_content IS NULL \
           AND m.content <> '' \
           AND NOT EXISTS (SELECT 1 FROM message_embeddings e WHERE e.message_seq = m.seq) \
         ORDER BY m.seq DESC LIMIT ?",
    )
    .bind(&device.user_id)
    .bind(limit)
    .fetch_all(&state.db)
    .await?;
    let mut indexed = 0;
    let mut failed = 0;
    for (seq, content, bot_id, conversation_id, _user_id) in rows {
        let text: String = content.chars().take(8_000).collect();
        let Ok(vector) = state.memories.embed(&text).await else {
            failed += 1;
            continue;
        };
        let Ok(embedding_json) = serde_json::to_string(&vector) else {
            failed += 1;
            continue;
        };
        let content_hash = format!("{:x}", sha2::Sha256::digest(text.as_bytes()));
        sqlx::query(
            "INSERT INTO message_embeddings(message_seq, user_id, bot_id, conversation_id, content_hash, embedding_json, model, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(message_seq) DO UPDATE SET content_hash = excluded.content_hash, embedding_json = excluded.embedding_json, model = excluded.model, created_at = excluded.created_at",
        )
        .bind(seq)
        .bind(&device.user_id)
        .bind(&bot_id)
        .bind(&conversation_id)
        .bind(&content_hash)
        .bind(&embedding_json)
        .bind(&state.config.embedding_model)
        .bind(crate::db::now_iso())
        .execute(&state.db)
        .await?;
        indexed += 1;
    }
    let remaining: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM messages m JOIN conversations c ON c.id = m.conversation_id \
         WHERE c.user_id = ? AND m.role IN ('user','assistant') AND m.draft_content IS NULL \
           AND m.content <> '' \
           AND NOT EXISTS (SELECT 1 FROM message_embeddings e WHERE e.message_seq = m.seq)",
    )
    .bind(&device.user_id)
    .fetch_one(&state.db)
    .await?;
    Ok(Json(json!({
        "indexed": indexed,
        "failed": failed,
        "remaining": remaining,
    })))
}

async fn search_fts(
    state: &AppState,
    user_id: &str,
    q: &str,
    limit: i64,
    filters: &Filters,
) -> Result<Vec<HitRow>, sqlx::Error> {
    let Some(query) = fts_query(q) else {
        return Ok(vec![]);
    };
    let mut builder = QueryBuilder::<Sqlite>::new(
        "SELECT m.seq, m.conversation_id, c.title AS conversation_title, m.role, \
                snippet(messages_fts, 0, '', '', '…', 24) AS snippet, m.created_at \
         FROM messages_fts \
         JOIN messages m ON m.seq = messages_fts.rowid \
         JOIN conversations c ON c.id = m.conversation_id \
         WHERE messages_fts MATCH ",
    );
    builder.push_bind(query);
    builder.push(" AND m.draft_content IS NULL AND c.user_id = ");
    builder.push_bind(user_id);
    apply_filters(&mut builder, filters);
    builder.push(" ORDER BY bm25(messages_fts) LIMIT ");
    builder.push_bind(limit);
    builder
        .build_query_as::<HitRow>()
        .fetch_all(&state.db)
        .await
}

async fn search_like(
    state: &AppState,
    user_id: &str,
    q: &str,
    limit: i64,
    filters: &Filters,
) -> Result<Vec<HitRow>, sqlx::Error> {
    let escaped = q
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let like = format!("%{escaped}%");
    let mut builder = QueryBuilder::<Sqlite>::new(
        "SELECT m.seq, m.conversation_id, c.title AS conversation_title, m.role, \
                m.content AS snippet, m.created_at \
         FROM messages m JOIN conversations c ON c.id = m.conversation_id \
         WHERE m.draft_content IS NULL AND m.content LIKE ",
    );
    builder.push_bind(like);
    builder.push(" ESCAPE '\\' AND c.user_id = ");
    builder.push_bind(user_id);
    apply_filters(&mut builder, filters);
    builder.push(" ORDER BY m.seq DESC LIMIT ");
    builder.push_bind(limit);
    builder
        .build_query_as::<HitRow>()
        .fetch_all(&state.db)
        .await
}

fn apply_filters(builder: &mut QueryBuilder<'_, Sqlite>, filters: &Filters) {
    if let Some(bot_id) = &filters.bot_id {
        builder.push(" AND c.bot_id = ");
        builder.push_bind(bot_id.clone());
    }
    if let Some(conversation_id) = &filters.conversation_id {
        builder.push(" AND m.conversation_id = ");
        builder.push_bind(conversation_id.clone());
    }
    if let Some(role) = &filters.role {
        builder.push(" AND m.role = ");
        builder.push_bind(role.clone());
    }
    if let Some(since) = &filters.since {
        builder.push(" AND m.created_at >= ");
        builder.push_bind(since.clone());
    }
    if let Some(until) = &filters.until {
        builder.push(" AND m.created_at <= ");
        builder.push_bind(until.clone());
    }
}

/// Accept either RFC3339 timestamps or plain `YYYY-MM-DD` dates. Dates expand
/// to the start/end of the day so `until` includes the named day.
fn normalize_time(value: &str, end_of_day: bool) -> Result<String, ApiError> {
    let value = value.trim();
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(value) {
        return Ok(parsed
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true));
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| {
        ApiError::BadRequest("since/until must be RFC3339 timestamps or YYYY-MM-DD dates".into())
    })?;
    let time = if end_of_day {
        date.and_hms_milli_opt(23, 59, 59, 999)
    } else {
        date.and_hms_milli_opt(0, 0, 0, 0)
    }
    .ok_or_else(|| ApiError::BadRequest("invalid since/until date".into()))?;
    Ok(Utc
        .from_utc_datetime(&time)
        .to_rfc3339_opts(SecondsFormat::Millis, true))
}

fn fts_query(q: &str) -> Option<String> {
    let terms: Vec<String> = q
        .split(|value: char| !value.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .map(|term| format!("\"{}\"*", term.replace('"', "\"\"")))
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" AND "))
    }
}

fn contains_cjk(value: &str) -> bool {
    value.chars().any(|character| {
        matches!(
            character as u32,
            0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
        )
    })
}

fn trigram_candidate(q: &str) -> bool {
    let q = q.trim();
    contains_cjk(q) && !q.chars().any(char::is_whitespace) && q.chars().count() >= 3
}

fn trigram_query(q: &str) -> Option<String> {
    let q = q.trim();
    if q.is_empty() {
        return None;
    }
    Some(format!("\"{}\"", q.replace('"', "\"\"")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_substring_queries_use_trigram() {
        assert!(trigram_candidate("中文检索"));
        assert!(!trigram_candidate("测试"));
        assert!(!trigram_candidate("中文"));
        assert!(!trigram_candidate("alpha beta"));
        assert!(!trigram_candidate("alpha"));
        assert_eq!(trigram_query("中文检索"), Some("\"中文检索\"".into()));
    }
}
