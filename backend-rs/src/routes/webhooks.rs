use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::jobs;
use crate::services::users;
use crate::state::AppState;

pub use crate::db::models::WebhookRow;

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct WebhookTriggered {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(type = "unknown")]
    pub run: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct WebhookDeliveryResponse {
    pub id: String,
    pub status: String,
    pub turn_id: Option<String>,
    pub conversation_id: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct WebhookDeliveries {
    pub deliveries: Vec<WebhookDeliveryResponse>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct WebhookSecretRotated {
    pub id: String,
    pub secret: String,
    pub rotated_at: String,
}

#[derive(Deserialize)]
pub struct WebhookCreate {
    pub event_name: Option<String>,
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
    pub event_name: Option<String>,
    pub name: Option<String>,
    pub prompt_template: Option<String>,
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

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct WebhookResponse {
    pub event_name: Option<String>,
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub name: String,
    pub secret: String,
    pub prompt_template: String,
    pub conversation_id: Option<String>,
    pub job_id: Option<String>,
    pub enabled: bool,
    pub signature_required: bool,
    pub created_at: String,
}

impl From<&WebhookRow> for WebhookResponse {
    fn from(row: &WebhookRow) -> Self {
        Self {
            id: row.id.clone(),
            user_id: row.user_id.clone(),
            bot_id: row.bot_id.clone(),
            name: row.name.clone(),
            secret: row.secret.clone(),
            event_name: row.event_name.clone(),
            prompt_template: row.prompt_template.clone(),
            conversation_id: row.conversation_id.clone(),
            job_id: row.job_id.clone(),
            enabled: row.enabled != 0,
            signature_required: row.signature_required != 0,
            created_at: row.created_at.clone(),
        }
    }
}

fn serialize(row: &WebhookRow) -> WebhookResponse {
    WebhookResponse::from(row)
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<Vec<WebhookResponse>>> {
    let rows: Vec<WebhookRow> =
        crate::db::webhooks::list_for_user(&state.db, &device.user_id).await?;
    Ok(Json(rows.iter().map(serialize).collect::<Vec<_>>()))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<WebhookCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<WebhookResponse>)> {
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
        let Some(conversation_bot) =
            crate::db::conversations::bot_id(&state.db, conversation_id, &device.user_id).await?
        else {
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
    validate_event(
        body.event_name.as_deref(),
        body.conversation_id.as_deref(),
        job_id,
        body.signature_required,
    )?;
    crate::db::webhooks::create(
        &state.db,
        &id,
        &device.user_id,
        &bot_id,
        body.name.trim(),
        &secret,
        body.prompt_template.trim(),
        body.conversation_id.as_deref(),
        job_id,
        body.enabled,
        body.signature_required,
        body.event_name.as_deref(),
        &now_iso(),
    )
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
) -> ApiResult<Json<WebhookResponse>> {
    Ok(Json(serialize(
        &fetch(&state, &webhook_id, &device.user_id).await?,
    )))
}

pub async fn update(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    device: Device,
    Json(body): Json<WebhookUpdate>,
) -> ApiResult<Json<WebhookResponse>> {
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
    let event_name = body.event_name.or(row.event_name);
    validate_event(
        event_name.as_deref(),
        row.conversation_id.as_deref(),
        job_id.as_deref(),
        signature_required,
    )?;
    crate::db::webhooks::update(
        &state.db,
        &webhook_id,
        &device.user_id,
        name.trim(),
        prompt.trim(),
        job_id.as_deref(),
        enabled,
        signature_required,
        event_name.as_deref(),
    )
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
    let deleted = crate::db::webhooks::delete(&state.db, &webhook_id, &device.user_id).await?;
    if !deleted {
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
) -> ApiResult<Json<WebhookSecretRotated>> {
    let row = fetch(&state, &webhook_id, &device.user_id).await?;
    let secret = uuid::Uuid::new_v4().simple().to_string();
    crate::db::webhooks::set_secret(&state.db, &webhook_id, &device.user_id, &secret).await?;
    let _ = crate::db::webhooks::delete_nonces(&state.db, &webhook_id).await;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "webhook.secret_rotated",
        Some(&webhook_id),
        json!({"name": row.name}),
    )
    .await;
    Ok(Json(WebhookSecretRotated {
        id: row.id,
        secret,
        rotated_at: now_iso(),
    }))
}

pub async fn deliveries(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    Query(query): Query<DeliveryQuery>,
    device: Device,
) -> ApiResult<Json<WebhookDeliveries>> {
    fetch(&state, &webhook_id, &device.user_id).await?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let offset = query.offset.unwrap_or(0).max(0);
    let rows =
        crate::db::webhooks::deliveries(&state.db, &webhook_id, &device.user_id, limit, offset)
            .await?;
    Ok(Json(WebhookDeliveries {
        deliveries: rows
            .into_iter()
            .map(
                |(id, status, turn_id, conversation_id, error, created_at)| {
                    WebhookDeliveryResponse {
                        id,
                        status,
                        turn_id,
                        conversation_id,
                        error,
                        created_at,
                    }
                },
            )
            .collect(),
        limit,
        offset,
    }))
}

pub async fn trigger(
    State(state): State<AppState>,
    Path(secret): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<WebhookTriggered>> {
    let row: Option<WebhookRow> = crate::db::webhooks::find_by_secret(&state.db, &secret).await?;
    let Some(row) = row else {
        return Err(ApiError::NotFound("webhook not found".into()));
    };
    if !state.rate_limiter.check_webhook(&secret) {
        return Err(refuse(
            &state,
            &row,
            "rejected",
            None,
            Some("rate limited"),
            ApiError::TooManyRequests("too many webhook calls; try again later".into()),
        )
        .await);
    }
    verify_request(&state, &row, &headers, &body, row.signature_required != 0).await?;
    let payload: Value = if body.is_empty() {
        Value::Null
    } else {
        match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(_) => {
                return Err(refuse(
                    &state,
                    &row,
                    "rejected",
                    None,
                    Some("webhook body must be valid JSON"),
                    ApiError::BadRequest("webhook body must be valid JSON".into()),
                )
                .await);
            }
        }
    };
    if let Some(job_id) = row.job_id.as_deref() {
        if crate::services::settings::scheduler_paused(&state.db, &row.user_id).await? {
            return Err(refuse(
                &state,
                &row,
                "rejected",
                None,
                Some("scheduler is paused"),
                ApiError::Conflict("scheduler is paused".into()),
            )
            .await);
        }
        let input = (!payload.is_null()).then_some(&payload);
        let run = match state
            .scheduler
            .run_job_with_payload(job_id, "webhook", input)
            .await
        {
            Ok(Some(run)) => run,
            Ok(None) => {
                return Err(refuse(
                    &state,
                    &row,
                    "rejected",
                    None,
                    Some("job is disabled or already running"),
                    ApiError::Conflict("job is disabled or already running".into()),
                )
                .await);
            }
            Err(error) => {
                return Err(refuse(
                    &state,
                    &row,
                    "failed",
                    None,
                    Some(&error.to_string()),
                    ApiError::Internal(error.to_string()),
                )
                .await);
            }
        };
        let turn_id = run
            .get("turn_id")
            .and_then(Value::as_str)
            .map(str::to_string);
        let conversation_id: Option<String> = match turn_id.as_deref() {
            Some(turn_id) => crate::db::turns::conversation_id_of(&state.db, turn_id).await?,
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
        return Ok(Json(WebhookTriggered {
            status: "accepted".into(),
            job_id: Some(job_id.to_string()),
            run: Some(run),
            turn_id,
            conversation_id,
        }));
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

    let conversation_id = match row.conversation_id.as_deref() {
        Some(id) => id.to_string(),
        None => {
            let id = uuid::Uuid::new_v4().simple().to_string();
            crate::db::conversations::create(
                &state.db,
                &id,
                &row.user_id,
                &row.bot_id,
                &format!("Webhook · {}", row.name),
                &now_iso(),
            )
            .await?;
            id
        }
    };
    let turn_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    let create_guard = crate::agent::runtime::TURN_CREATE_LOCK.lock().await;
    let mut client_msg_id = format!("hook:{turn_id}");
    if let Some(expected) = row.event_name.as_deref() {
        use sha2::{Digest, Sha256};
        if payload.get("event").and_then(Value::as_str) != Some(expected) {
            return Ok(Json(WebhookTriggered {
                status: "ignored".into(),
                job_id: None,
                run: None,
                conversation_id: None,
                turn_id: None,
            }));
        }
        let delivery = payload
            .get("id")
            .and_then(Value::as_str)
            .or_else(|| {
                headers
                    .get("x-github-delivery")
                    .and_then(|v| v.to_str().ok())
            })
            .or_else(|| headers.get("idempotency-key").and_then(|v| v.to_str().ok()))
            .filter(|s| !s.trim().is_empty() && s.len() <= 256)
            .ok_or_else(|| ApiError::BadRequest("请提供事件编号 id".into()))?;
        client_msg_id = format!(
            "hook:{:x}",
            Sha256::digest(format!("{}|{}|{}", row.id, expected, delivery))
        );
        if let Some(existing) =
            crate::db::turns::find_by_client_msg_id(&state.db, &conversation_id, &client_msg_id)
                .await?
        {
            return Ok(Json(WebhookTriggered {
                status: "accepted".into(),
                job_id: None,
                run: None,
                conversation_id: Some(conversation_id),
                turn_id: Some(existing.id),
            }));
        }
    }
    if let Some(active) = crate::agent::runtime::active_turn_id(&state.db, &conversation_id).await?
    {
        return Err(refuse(
            &state,
            &row,
            "rejected",
            Some(&conversation_id),
            Some(&format!(
                "conversation already has an active turn: {active}"
            )),
            ApiError::Conflict(format!("conversation already has an active turn: {active}")),
        )
        .await);
    }
    let limit = state.config.max_concurrent_turns_per_user;
    if limit > 0
        && crate::agent::runtime::active_user_turn_count(&state.db, &row.user_id).await?
            >= limit as i64
    {
        return Err(refuse(
            &state,
            &row,
            "rejected",
            Some(&conversation_id),
            Some("user active turn limit reached"),
            ApiError::TooManyRequests(format!("user already has {limit} active turns")),
        )
        .await);
    }
    if row.event_name.is_some() {
        let fresh = crate::db::webhooks::find_by_secret(&state.db, &secret)
            .await?
            .ok_or_else(|| ApiError::NotFound("请选择启用的事件计划".into()))?;
        if fresh.id != row.id
            || fresh.event_name != row.event_name
            || fresh.prompt_template != row.prompt_template
            || !crate::db::account_limits::active(&state.db, &row.user_id).await?
            || crate::db::conversations::bot_id_unarchived(
                &state.db,
                &conversation_id,
                &row.user_id,
            )
            .await?
            .as_ref()
                != Some(&row.bot_id)
            || crate::services::settings::scheduler_paused(&state.db, &row.user_id).await?
        {
            return Err(ApiError::Conflict("请核对当前计划和接收位置".into()));
        }
    }
    crate::db::turns::insert_queued(
        &state.db,
        crate::db::turns::NewTurn {
            id: &turn_id,
            conversation_id: &conversation_id,
            user_id: &row.user_id,
            bot_id: &row.bot_id,
            client_msg_id: Some(&client_msg_id),
            origin: "webhook",
            system_prompt: None,
            provider_override: None,
            model_override: None,
            created_at: &created,
        },
    )
    .await
    .map_err(|error| {
        if error.to_string().contains("UNIQUE constraint failed") {
            ApiError::Conflict("conversation already has an active turn".into())
        } else {
            ApiError::from(error)
        }
    })?;
    let turn = crate::db::turns::get(&state.db, &turn_id)
        .await?
        .ok_or_else(|| ApiError::Internal("turn was not persisted".into()))?;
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
    Ok(Json(WebhookTriggered {
        status: "accepted".into(),
        job_id: None,
        run: None,
        turn_id: Some(turn_id),
        conversation_id: Some(conversation_id),
    }))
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

async fn verify_request(
    state: &AppState,
    row: &WebhookRow,
    headers: &HeaderMap,
    body: &Bytes,
    signature_required: bool,
) -> ApiResult<()> {
    if !signature_required {
        return Ok(());
    }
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
        return Err(refuse(
            state,
            row,
            "rejected",
            None,
            Some("missing webhook timestamp"),
            ApiError::Unauthorized("missing webhook timestamp".into()),
        )
        .await);
    };
    let now = chrono::Utc::now().timestamp();
    if (now - timestamp).abs() > 300 {
        return Err(refuse(
            state,
            row,
            "rejected",
            None,
            Some("stale webhook timestamp"),
            ApiError::Unauthorized("webhook timestamp is outside the allowed window".into()),
        )
        .await);
    }
    let Some(nonce) = headers
        .get("x-webhook-nonce")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty() && value.len() <= 128)
    else {
        return Err(refuse(
            state,
            row,
            "rejected",
            None,
            Some("missing webhook nonce"),
            ApiError::Unauthorized("missing webhook nonce".into()),
        )
        .await);
    };
    if supplied.is_empty() || !verify_signature(&row.secret, timestamp, nonce, body, supplied) {
        return Err(refuse(
            state,
            row,
            "rejected",
            None,
            Some("invalid webhook signature"),
            ApiError::Unauthorized("invalid webhook signature".into()),
        )
        .await);
    }
    if !crate::db::webhooks::claim_nonce(&state.db, nonce, &row.id, &now_iso()).await? {
        return Err(refuse(
            state,
            row,
            "rejected",
            None,
            Some("webhook replay detected"),
            ApiError::Unauthorized("webhook replay detected".into()),
        )
        .await);
    }
    let cutoff = (chrono::Utc::now() - chrono::Duration::minutes(10))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let _ = crate::db::webhooks::prune_nonces(&state.db, &cutoff).await;
    Ok(())
}

async fn refuse(
    state: &AppState,
    row: &WebhookRow,
    status: &str,
    conversation_id: Option<&str>,
    note: Option<&str>,
    error: ApiError,
) -> ApiError {
    record_delivery(
        state,
        &row.id,
        &row.user_id,
        status,
        None,
        conversation_id,
        note,
    )
    .await;
    error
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
    let _ = crate::db::webhooks::record_delivery(
        &state.db,
        &id,
        webhook_id,
        user_id,
        status,
        turn_id,
        conversation_id,
        error,
        &now_iso(),
    )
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
    Ok(crate::db::webhooks::find_for_user(&state.db, id, user_id).await?)
}

fn validate_event(
    name: Option<&str>,
    conversation: Option<&str>,
    job: Option<&str>,
    signed: bool,
) -> ApiResult<()> {
    if let Some(name) = name {
        if conversation.is_none()
            || job.is_some()
            || !signed
            || name.trim() != name
            || name.is_empty()
            || name.len() > 100
            || name.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(ApiError::BadRequest(
                "请为签名事件填写名称和接收对话".into(),
            ));
        }
    }
    Ok(())
}
