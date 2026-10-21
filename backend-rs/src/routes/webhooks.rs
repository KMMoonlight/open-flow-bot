use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::FromRow;

use crate::agent::runtime::TurnRow;
use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::jobs;
use crate::services::users;
use crate::state::AppState;

#[derive(FromRow)]
struct WebhookRow {
    id: String,
    user_id: String,
    bot_id: String,
    name: String,
    secret: String,
    prompt_template: String,
    conversation_id: Option<String>,
    /// When set, triggers this scheduled job instead of creating a turn.
    job_id: Option<String>,
    enabled: i64,
    signature_required: i64,
    created_at: String,
}

#[derive(Deserialize)]
pub struct WebhookCreate {
    pub bot_id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub prompt_template: String,
    pub conversation_id: Option<String>,
    pub job_id: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub signature_required: bool,
}

#[derive(Deserialize)]
pub struct WebhookUpdate {
    pub name: Option<String>,
    pub prompt_template: Option<String>,
    /// Empty string clears the job binding.
    pub job_id: Option<String>,
    pub enabled: Option<bool>,
    pub signature_required: Option<bool>,
}

#[derive(Deserialize)]
pub struct DeliveryQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

fn default_true() -> bool {
    true
}

fn serialize(row: &WebhookRow) -> Value {
    json!({
        "id": row.id,
        "user_id": row.user_id,
        "bot_id": row.bot_id,
        "name": row.name,
        "secret": row.secret,
        "prompt_template": row.prompt_template,
        "conversation_id": row.conversation_id,
        "job_id": row.job_id,
        "enabled": row.enabled != 0,
        "signature_required": row.signature_required != 0,
        "created_at": row.created_at,
    })
}

pub async fn list(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let rows: Vec<WebhookRow> =
        sqlx::query_as("SELECT * FROM webhooks WHERE user_id = ? ORDER BY created_at DESC")
            .bind(&device.user_id)
            .fetch_all(&state.db)
            .await?;
    Ok(Json(Value::Array(rows.iter().map(serialize).collect())))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<WebhookCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    let job_id = body
        .job_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if body.name.trim().is_empty() || (job_id.is_none() && body.prompt_template.trim().is_empty()) {
        return Err(ApiError::BadRequest(
            "name and prompt_template (or job_id) are required".into(),
        ));
    }
    if let Some(job_id) = job_id {
        let job = jobs::get_job(&state.db, job_id)
            .await
            .map_err(|error| ApiError::Internal(error.to_string()))?;
        if job.is_none_or(|job| job.user_id != device.user_id) {
            return Err(ApiError::NotFound("job not found".into()));
        }
    }
    let mut bot_id = body.bot_id.clone();
    if let Some(conversation_id) = &body.conversation_id {
        let exists: Option<(String,)> =
            sqlx::query_as("SELECT bot_id FROM conversations WHERE id = ? AND user_id = ?")
                .bind(conversation_id)
                .bind(&device.user_id)
                .fetch_optional(&state.db)
                .await?;
        let Some((conversation_bot,)) = exists else {
            return Err(ApiError::NotFound("conversation not found".into()));
        };
        bot_id = Some(conversation_bot);
    }
    let bot_id = match bot_id.as_deref() {
        Some(bot_id) => {
            if users::bot_for_user(&state.db, bot_id, &device.user_id)
                .await?
                .is_none()
            {
                return Err(ApiError::NotFound("bot not found".into()));
            }
            bot_id.to_string()
        }
        None => users::ensure_default_bot(&state.db, &device.user_id).await?,
    };
    let id = uuid::Uuid::new_v4().simple().to_string();
    let secret = uuid::Uuid::new_v4().simple().to_string();
    sqlx::query(
        "INSERT INTO webhooks(id, user_id, bot_id, name, secret, prompt_template, conversation_id, job_id, enabled, signature_required, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&device.user_id)
    .bind(&bot_id)
    .bind(body.name.trim())
    .bind(&secret)
    .bind(body.prompt_template.trim())
    .bind(&body.conversation_id)
    .bind(job_id)
    .bind(if body.enabled { 1 } else { 0 })
    .bind(if body.signature_required { 1 } else { 0 })
    .bind(now_iso())
    .execute(&state.db)
    .await?;
    let row = fetch(&state, &id, &device.user_id).await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "webhook.created",
        Some(&id),
        json!({"name": row.name}),
    )
    .await;
    Ok((axum::http::StatusCode::CREATED, Json(serialize(&row))))
}

pub async fn get(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    Ok(Json(serialize(
        &fetch(&state, &webhook_id, &device.user_id).await?,
    )))
}

pub async fn update(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    device: Device,
    Json(body): Json<WebhookUpdate>,
) -> ApiResult<Json<Value>> {
    let Some(row) = fetch_optional(&state, &webhook_id, &device.user_id).await? else {
        return Err(ApiError::NotFound("webhook not found".into()));
    };
    let name = body.name.unwrap_or(row.name);
    let prompt = body.prompt_template.unwrap_or(row.prompt_template);
    let job_id = match body.job_id {
        Some(value) => {
            let value = value.trim().to_string();
            if value.is_empty() { None } else { Some(value) }
        }
        None => row.job_id,
    };
    let enabled = body.enabled.unwrap_or(row.enabled != 0);
    let signature_required = body
        .signature_required
        .unwrap_or(row.signature_required != 0);
    if name.trim().is_empty() || (job_id.is_none() && prompt.trim().is_empty()) {
        return Err(ApiError::BadRequest(
            "name and prompt_template (or job_id) are required".into(),
        ));
    }
    if let Some(job_id) = job_id.as_deref() {
        let job = jobs::get_job(&state.db, job_id)
            .await
            .map_err(|error| ApiError::Internal(error.to_string()))?;
        if job.is_none_or(|job| job.user_id != device.user_id) {
            return Err(ApiError::NotFound("job not found".into()));
        }
    }
    sqlx::query(
        "UPDATE webhooks SET name = ?, prompt_template = ?, job_id = ?, enabled = ?, signature_required = ? WHERE id = ?",
    )
        .bind(name.trim())
        .bind(prompt.trim())
        .bind(&job_id)
        .bind(if enabled { 1 } else { 0 })
        .bind(if signature_required { 1 } else { 0 })
        .bind(&webhook_id)
        .execute(&state.db)
        .await?;
    let row = fetch(&state, &webhook_id, &device.user_id).await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "webhook.updated",
        Some(&webhook_id),
        json!({"name": row.name, "enabled": row.enabled != 0}),
    )
    .await;
    Ok(Json(serialize(&row)))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let result = sqlx::query("DELETE FROM webhooks WHERE id = ? AND user_id = ?")
        .bind(&webhook_id)
        .bind(&device.user_id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound("webhook not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "webhook.deleted",
        Some(&webhook_id),
        json!({}),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn rotate_secret(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let row = fetch(&state, &webhook_id, &device.user_id).await?;
    let secret = uuid::Uuid::new_v4().simple().to_string();
    sqlx::query("UPDATE webhooks SET secret = ? WHERE id = ? AND user_id = ?")
        .bind(&secret)
        .bind(&webhook_id)
        .bind(&device.user_id)
        .execute(&state.db)
        .await?;
    // Nonces issued under the old secret are no longer meaningful.
    let _ = sqlx::query("DELETE FROM webhook_nonces WHERE webhook_id = ?")
        .bind(&webhook_id)
        .execute(&state.db)
        .await;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "webhook.secret_rotated",
        Some(&webhook_id),
        json!({"name": row.name}),
    )
    .await;
    Ok(Json(json!({
        "id": row.id,
        "secret": secret,
        "rotated_at": now_iso(),
    })))
}

pub async fn deliveries(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    Query(query): Query<DeliveryQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    fetch(&state, &webhook_id, &device.user_id).await?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let offset = query.offset.unwrap_or(0).max(0);
    let rows: Vec<(String, String, Option<String>, Option<String>, Option<String>, String)> =
        sqlx::query_as(
            "SELECT id, status, turn_id, conversation_id, error, created_at FROM webhook_deliveries WHERE webhook_id = ? AND user_id = ? ORDER BY created_at DESC LIMIT ? OFFSET ?",
        )
        .bind(&webhook_id)
        .bind(&device.user_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&state.db)
        .await?;
    Ok(Json(json!({
        "deliveries": rows
            .into_iter()
            .map(|(id, status, turn_id, conversation_id, error, created_at)| json!({
                "id": id,
                "status": status,
                "turn_id": turn_id,
                "conversation_id": conversation_id,
                "error": error,
                "created_at": created_at,
            }))
            .collect::<Vec<_>>(),
        "limit": limit,
        "offset": offset,
    })))
}

pub async fn trigger(
    State(state): State<AppState>,
    Path(secret): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let row: Option<WebhookRow> =
        sqlx::query_as("SELECT * FROM webhooks WHERE secret = ? AND enabled = 1")
            .bind(&secret)
            .fetch_optional(&state.db)
            .await?;
    let Some(row) = row else {
        return Err(ApiError::NotFound("webhook not found".into()));
    };
    if !state.rate_limiter.check_webhook(&secret) {
        record_delivery(
            &state,
            &row.id,
            &row.user_id,
            "rejected",
            None,
            None,
            Some("rate limited"),
        )
        .await;
        return Err(ApiError::TooManyRequests(
            "too many webhook calls; try again later".into(),
        ));
    }
    if row.signature_required != 0 {
        let supplied = headers
            .get("x-webhook-signature")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("sha256="))
            .unwrap_or_default();
        let Some(timestamp) = headers
            .get("x-webhook-timestamp")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<i64>().ok())
        else {
            record_delivery(
                &state,
                &row.id,
                &row.user_id,
                "rejected",
                None,
                None,
                Some("missing webhook timestamp"),
            )
            .await;
            return Err(ApiError::Unauthorized("missing webhook timestamp".into()));
        };
        let now = chrono::Utc::now().timestamp();
        if (now - timestamp).abs() > 300 {
            record_delivery(
                &state,
                &row.id,
                &row.user_id,
                "rejected",
                None,
                None,
                Some("stale webhook timestamp"),
            )
            .await;
            return Err(ApiError::Unauthorized(
                "webhook timestamp is outside the allowed window".into(),
            ));
        }
        let Some(nonce) = headers
            .get("x-webhook-nonce")
            .and_then(|value| value.to_str().ok())
            .filter(|value| !value.is_empty() && value.len() <= 128)
        else {
            record_delivery(
                &state,
                &row.id,
                &row.user_id,
                "rejected",
                None,
                None,
                Some("missing webhook nonce"),
            )
            .await;
            return Err(ApiError::Unauthorized("missing webhook nonce".into()));
        };
        if supplied.is_empty() || !verify_signature(&row.secret, timestamp, nonce, &body, supplied)
        {
            record_delivery(
                &state,
                &row.id,
                &row.user_id,
                "rejected",
                None,
                None,
                Some("invalid webhook signature"),
            )
            .await;
            return Err(ApiError::Unauthorized("invalid webhook signature".into()));
        }
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO webhook_nonces(nonce, webhook_id, created_at) VALUES(?, ?, ?)",
        )
        .bind(nonce)
        .bind(&row.id)
        .bind(now_iso())
        .execute(&state.db)
        .await?;
        if inserted.rows_affected() == 0 {
            record_delivery(
                &state,
                &row.id,
                &row.user_id,
                "rejected",
                None,
                None,
                Some("webhook replay detected"),
            )
            .await;
            return Err(ApiError::Unauthorized("webhook replay detected".into()));
        }
        let cutoff = (chrono::Utc::now() - chrono::Duration::minutes(10))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let _ = sqlx::query("DELETE FROM webhook_nonces WHERE created_at < ?")
            .bind(cutoff)
            .execute(&state.db)
            .await;
    }
    let payload: Value = if body.is_empty() {
        Value::Null
    } else {
        match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(_) => {
                record_delivery(
                    &state,
                    &row.id,
                    &row.user_id,
                    "rejected",
                    None,
                    None,
                    Some("webhook body must be valid JSON"),
                )
                .await;
                return Err(ApiError::BadRequest(
                    "webhook body must be valid JSON".into(),
                ));
            }
        }
    };
    if let Some(job_id) = row.job_id.as_deref() {
        if crate::services::settings::scheduler_paused(&state.db, &row.user_id).await? {
            record_delivery(
                &state,
                &row.id,
                &row.user_id,
                "rejected",
                None,
                None,
                Some("scheduler is paused"),
            )
            .await;
            return Err(ApiError::Conflict("scheduler is paused".into()));
        }
        let input = (!payload.is_null()).then_some(&payload);
        let run = match state
            .scheduler
            .run_job_with_payload(job_id, "webhook", input)
            .await
        {
            Ok(Some(run)) => run,
            Ok(None) => {
                record_delivery(
                    &state,
                    &row.id,
                    &row.user_id,
                    "rejected",
                    None,
                    None,
                    Some("job is disabled or already running"),
                )
                .await;
                return Err(ApiError::Conflict(
                    "job is disabled or already running".into(),
                ));
            }
            Err(error) => {
                record_delivery(
                    &state,
                    &row.id,
                    &row.user_id,
                    "failed",
                    None,
                    None,
                    Some(&error.to_string()),
                )
                .await;
                return Err(ApiError::Internal(error.to_string()));
            }
        };
        let turn_id = run
            .get("turn_id")
            .and_then(Value::as_str)
            .map(str::to_string);
        let conversation_id: Option<String> = match turn_id.as_deref() {
            Some(turn_id) => {
                sqlx::query_scalar("SELECT conversation_id FROM turns WHERE id = ?")
                    .bind(turn_id)
                    .fetch_optional(&state.db)
                    .await?
            }
            None => None,
        };
        let _ = audit::record(
            &state.db,
            None,
            "webhook.triggered",
            Some(&row.id),
            json!({
                "job_id": job_id,
                "run_id": run.get("id"),
                "user_id": row.user_id,
                "bot_id": row.bot_id,
            }),
        )
        .await;
        record_delivery(
            &state,
            &row.id,
            &row.user_id,
            "accepted",
            turn_id.as_deref(),
            conversation_id.as_deref(),
            None,
        )
        .await;
        return Ok(Json(json!({
            "status": "accepted",
            "job_id": job_id,
            "run": run,
            "turn_id": turn_id,
            "conversation_id": conversation_id,
        })));
    }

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
                "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(&row.user_id)
            .bind(&row.bot_id)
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
    let create_guard = crate::agent::runtime::TURN_CREATE_LOCK.lock().await;
    if let Some(active) = crate::agent::runtime::active_turn_id(&state.db, &conversation_id).await?
    {
        record_delivery(
            &state,
            &row.id,
            &row.user_id,
            "rejected",
            None,
            Some(&conversation_id),
            Some(&format!(
                "conversation already has an active turn: {active}"
            )),
        )
        .await;
        return Err(ApiError::Conflict(format!(
            "conversation already has an active turn: {active}"
        )));
    }
    let limit = state.config.max_concurrent_turns_per_user;
    if limit > 0
        && crate::agent::runtime::active_user_turn_count(&state.db, &row.user_id).await?
            >= limit as i64
    {
        record_delivery(
            &state,
            &row.id,
            &row.user_id,
            "rejected",
            None,
            Some(&conversation_id),
            Some("user active turn limit reached"),
        )
        .await;
        return Err(ApiError::TooManyRequests(format!(
            "user already has {limit} active turns"
        )));
    }
    sqlx::query(
        "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, client_msg_id, origin, created_at) VALUES(?, ?, ?, ?, 'queued', ?, 'webhook', ?)",
    )
    .bind(&turn_id)
    .bind(&conversation_id)
    .bind(&row.user_id)
    .bind(&row.bot_id)
    .bind(format!("hook:{turn_id}"))
    .bind(&created)
    .execute(&state.db)
    .await
    .map_err(|error| {
        if error.to_string().contains("UNIQUE constraint failed") {
            ApiError::Conflict("conversation already has an active turn".into())
        } else {
            ApiError::from(error)
        }
    })?;
    let turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(&state.db)
        .await?;
    drop(create_guard);
    state.runtime.append_user_message(&turn, &prompt).await?;
    let _ = audit::record(
        &state.db,
        None,
        "webhook.triggered",
        Some(&row.id),
        json!({"turn_id": turn_id, "conversation_id": conversation_id, "user_id": row.user_id, "bot_id": row.bot_id}),
    )
    .await;
    record_delivery(
        &state,
        &row.id,
        &row.user_id,
        "accepted",
        Some(&turn_id),
        Some(&conversation_id),
        None,
    )
    .await;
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

fn verify_signature(
    secret: &str,
    timestamp: i64,
    nonce: &str,
    body: &[u8],
    supplied_hex: &str,
) -> bool {
    let Some(supplied) = hex_decode(supplied_hex) else {
        return false;
    };
    type HmacSha256 = Hmac<Sha256>;
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
    mac.update(format!("{timestamp}.{nonce}.").as_bytes());
    mac.update(body);
    mac.verify_slice(&supplied).is_ok()
}

fn hex_decode(value: &str) -> Option<Vec<u8>> {
    if value.len() % 2 != 0 {
        return None;
    }
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).ok())
        .collect()
}

async fn record_delivery(
    state: &AppState,
    webhook_id: &str,
    user_id: &str,
    status: &str,
    turn_id: Option<&str>,
    conversation_id: Option<&str>,
    error: Option<&str>,
) {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let _ = sqlx::query(
        "INSERT INTO webhook_deliveries(id, webhook_id, user_id, status, turn_id, conversation_id, error, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(webhook_id)
    .bind(user_id)
    .bind(status)
    .bind(turn_id)
    .bind(conversation_id)
    .bind(error)
    .bind(now_iso())
    .execute(&state.db)
    .await;
}

async fn fetch(state: &AppState, id: &str, user_id: &str) -> ApiResult<WebhookRow> {
    fetch_optional(state, id, user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("webhook not found".into()))
}

async fn fetch_optional(
    state: &AppState,
    id: &str,
    user_id: &str,
) -> ApiResult<Option<WebhookRow>> {
    Ok(
        sqlx::query_as("SELECT * FROM webhooks WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(user_id)
            .fetch_optional(&state.db)
            .await?,
    )
}
