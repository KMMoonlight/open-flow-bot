use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct SearchQuery {
    q: String,
    #[serde(default = "default_limit")]
    limit: i64,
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
    content: String,
    created_at: String,
}

pub async fn search(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    let q = query.q.trim();
    if q.chars().count() < 2 {
        return Err(ApiError::BadRequest(
            "query must be at least 2 characters".into(),
        ));
    }
    let escaped = q
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let like = format!("%{escaped}%");
    let rows: Vec<HitRow> = sqlx::query_as(
        "SELECT m.seq, m.conversation_id, c.title AS conversation_title, m.role, m.content, m.created_at \
         FROM messages m JOIN conversations c ON c.id = m.conversation_id \
         WHERE m.content LIKE ? ESCAPE '\\' ORDER BY m.seq DESC LIMIT ?",
    )
    .bind(&like)
    .bind(query.limit.clamp(1, 100))
    .fetch_all(&state.db)
    .await?;
    let hits: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let content = row.content.split_whitespace().collect::<Vec<_>>().join(" ");
            let index = content.to_lowercase().find(&q.to_lowercase()).unwrap_or(0);
            let start = index.saturating_sub(80);
            let snippet: String = content.chars().skip(start).take(240).collect();
            json!({
                "seq": row.seq,
                "conversation_id": row.conversation_id,
                "conversation_title": row.conversation_title,
                "role": row.role,
                "snippet": snippet,
                "created_at": row.created_at,
            })
        })
        .collect();
    Ok(Json(json!({"query": q, "hits": hits})))
}
