use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;

use crate::agent::runtime::TurnRow;
use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(FromRow)]
struct WebhookRow {
    id: String,
    name: String,
    secret: String,
    prompt_template: String,
    conversation_id: Option<String>,
    enabled: i64,
    created_at: String,
}

#[derive(Deserialize)]
pub struct WebhookCreate {
    pub name: String,
    pub prompt_template: String,
    pub conversation_id: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Deserialize)]
pub struct WebhookUpdate {
    pub name: Option<String>,
    pub prompt_template: Option<String>,
    pub enabled: Option<bool>,
}

fn default_true() -> bool {
    true
}

fn serialize(row: &WebhookRow) -> Value {
    json!({
        "id": row.id,
        "name": row.name,
        "secret": row.secret,
        "prompt_template": row.prompt_template,
        "conversation_id": row.conversation_id,
        "enabled": row.enabled != 0,
        "created_at": row.created_at,
    })
}

pub async fn list(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    let rows: Vec<WebhookRow> = sqlx::query_as("SELECT * FROM webhooks ORDER BY created_at DESC")
        .fetch_all(&state.db)
        .await?;
    Ok(Json(Value::Array(rows.iter().map(serialize).collect())))
}

pub async fn create(
    State(state): State<AppState>,
    _device: Device,
    Json(body): Json<WebhookCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    if body.name.trim().is_empty() || body.prompt_template.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "name and prompt_template are required".into(),
        ));
    }
    if let Some(conversation_id) = &body.conversation_id {
        let exists: Option<(String,)> = sqlx::query_as("SELECT id FROM conversations WHERE id = ?")
            .bind(conversation_id)
            .fetch_optional(&state.db)
            .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound("conversation not found".into()));
        }
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let secret = uuid::Uuid::new_v4().simple().to_string();
    sqlx::query(
        "INSERT INTO webhooks(id, name, secret, prompt_template, conversation_id, enabled, created_at) VALUES(?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(body.name.trim())
    .bind(&secret)
    .bind(body.prompt_template.trim())
    .bind(&body.conversation_id)
    .bind(if body.enabled { 1 } else { 0 })
    .bind(now_iso())
    .execute(&state.db)
    .await?;
    let row = fetch(&state, &id).await?;
    Ok((axum::http::StatusCode::CREATED, Json(serialize(&row))))
}

pub async fn get(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    Ok(Json(serialize(&fetch(&state, &webhook_id).await?)))
}

pub async fn update(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    _device: Device,
    Json(body): Json<WebhookUpdate>,
) -> ApiResult<Json<Value>> {
    let Some(row) = fetch_optional(&state, &webhook_id).await? else {
        return Err(ApiError::NotFound("webhook not found".into()));
    };
    let name = body.name.unwrap_or(row.name);
    let prompt = body.prompt_template.unwrap_or(row.prompt_template);
    let enabled = body.enabled.unwrap_or(row.enabled != 0);
    if name.trim().is_empty() || prompt.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "name and prompt_template are required".into(),
        ));
    }
    sqlx::query("UPDATE webhooks SET name = ?, prompt_template = ?, enabled = ? WHERE id = ?")
        .bind(name.trim())
        .bind(prompt.trim())
        .bind(if enabled { 1 } else { 0 })
        .bind(&webhook_id)
        .execute(&state.db)
        .await?;
    Ok(Json(serialize(&fetch(&state, &webhook_id).await?)))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    _device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let result = sqlx::query("DELETE FROM webhooks WHERE id = ?")
        .bind(&webhook_id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound("webhook not found".into()));
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn trigger(
    State(state): State<AppState>,
    Path(secret): Path<String>,
    body: Option<Json<Value>>,
) -> ApiResult<Json<Value>> {
    let row: Option<WebhookRow> =
        sqlx::query_as("SELECT * FROM webhooks WHERE secret = ? AND enabled = 1")
            .bind(&secret)
            .fetch_optional(&state.db)
            .await?;
    let Some(row) = row else {
        return Err(ApiError::NotFound("webhook not found".into()));
    };
    let payload = body.map(|Json(value)| value).unwrap_or(Value::Null);
    let text = payload
        .get("text")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| payload.to_string());
    let prompt = row
        .prompt_template
        .replace("{{text}}", &text)
        .replace("{{payload}}", &payload.to_string());

    let conversation_id = match row.conversation_id {
        Some(id) => id,
        None => {
            let id = uuid::Uuid::new_v4().simple().to_string();
            let created = now_iso();
            sqlx::query(
                "INSERT INTO conversations(id, title, created_at, updated_at) VALUES(?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(format!("Webhook · {}", row.name))
            .bind(&created)
            .bind(&created)
            .execute(&state.db)
            .await?;
            id
        }
    };
    let turn_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO turns(id, conversation_id, status, client_msg_id, created_at) VALUES(?, ?, 'queued', ?, ?)",
    )
    .bind(&turn_id)
    .bind(&conversation_id)
    .bind(format!("hook:{turn_id}"))
    .bind(&created)
    .execute(&state.db)
    .await?;
    let turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(&state.db)
        .await?;
    state.runtime.append_user_message(&turn, &prompt).await?;
    if state.config.turn_inline {
        state.runtime.run_turn(&turn_id).await?;
    } else {
        state.runtime.start_turn(turn_id.clone());
    }
    Ok(Json(json!({
        "status": "accepted",
        "turn_id": turn_id,
        "conversation_id": conversation_id,
    })))
}

async fn fetch(state: &AppState, id: &str) -> ApiResult<WebhookRow> {
    fetch_optional(state, id)
        .await?
        .ok_or_else(|| ApiError::NotFound("webhook not found".into()))
}

async fn fetch_optional(state: &AppState, id: &str) -> ApiResult<Option<WebhookRow>> {
    Ok(sqlx::query_as("SELECT * FROM webhooks WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?)
}
