use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::services::pairing::{consume_pairing_code, create_pairing_code};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct PairRequest {
    pub code: String,
    pub device_name: String,
    #[serde(default = "default_platform")]
    pub platform: String,
}

fn default_platform() -> String {
    "unknown".into()
}

pub async fn setup_status(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE revoked_at IS NULL")
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({"needs_pairing": count == 0})))
}

pub async fn pair(
    State(state): State<AppState>,
    Json(body): Json<PairRequest>,
) -> ApiResult<Json<Value>> {
    let (device, token) =
        consume_pairing_code(&state.db, &body.code, &body.device_name, &body.platform).await?;
    Ok(Json(json!({
        "device_id": device.id,
        "token": token,
        "server_version": state.version,
    })))
}

pub async fn me(device: Device) -> Json<Value> {
    Json(json!({
        "device_id": device.id,
        "name": device.name,
        "platform": device.platform,
        "created_at": device.created_at,
        "last_seen_at": device.last_seen_at,
    }))
}

pub async fn list_devices(
    State(state): State<AppState>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    let rows: Vec<Device> = sqlx::query_as("SELECT * FROM devices ORDER BY created_at DESC")
        .fetch_all(&state.db)
        .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.id,
                "name": row.name,
                "platform": row.platform,
                "created_at": row.created_at,
                "last_seen_at": row.last_seen_at,
                "revoked_at": row.revoked_at,
                "has_push": row.push_token.is_some(),
            })
        })
        .collect();
    Ok(Json(Value::Array(items)))
}

pub async fn revoke_device(
    State(state): State<AppState>,
    axum::extract::Path(device_id): axum::extract::Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let row: Option<(String,)> = sqlx::query_as("SELECT id FROM devices WHERE id = ?")
        .bind(&device_id)
        .fetch_optional(&state.db)
        .await?;
    if row.is_none() {
        return Err(ApiError::NotFound("device not found".into()));
    }
    let revoked = now_iso();
    sqlx::query("UPDATE devices SET revoked_at = ? WHERE id = ?")
        .bind(&revoked)
        .bind(&device_id)
        .execute(&state.db)
        .await?;
    let _ = sqlx::query(
        "INSERT INTO audit_log(device_id, action, target, created_at) VALUES(?, 'device.revoked', ?, ?)",
    )
    .bind(&device.id)
    .bind(&device_id)
    .bind(&revoked)
    .execute(&state.db)
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[allow(dead_code)]
pub async fn create_code(state: &AppState) -> ApiResult<String> {
    create_pairing_code(&state.db, 10).await
}
