use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::pairing::{consume_pairing_code, create_pairing_code_for_user, new_token};
use crate::services::password;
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

#[derive(Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub device_name: Option<String>,
}

#[derive(Deserialize)]
pub struct SetupPasswordRequest {
    pub password: String,
}

#[derive(Deserialize)]
pub struct ChangePasswordRequest {
    pub current: String,
    pub new: String,
}

pub async fn setup_status(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE disabled_at IS NULL")
        .fetch_one(&state.db)
        .await?;
    let with_password: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM users WHERE disabled_at IS NULL AND password_hash IS NOT NULL",
    )
    .fetch_one(&state.db)
    .await?;
    let devices: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE revoked_at IS NULL")
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({
        "needs_setup": users == 0,
        "needs_pairing": devices == 0,
        "needs_password": with_password == 0 && users > 0,
        "users": users,
        "devices": devices,
    })))
}

async fn create_web_device(
    state: &AppState,
    user_id: &str,
    device_name: &str,
) -> Result<(String, String), ApiError> {
    let device_id = uuid::Uuid::new_v4().simple().to_string();
    let token = new_token();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO devices(id, user_id, name, platform, token_hash, created_at, last_seen_at) VALUES(?, ?, ?, 'web', ?, ?, ?)",
    )
    .bind(&device_id)
    .bind(user_id)
    .bind(device_name.trim())
    .bind(crate::auth::hash_token(&token))
    .bind(&created)
    .bind(&created)
    .execute(&state.db)
    .await?;
    Ok((device_id, token))
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    if !state.rate_limiter.check_login(&ip) {
        return Err(ApiError::TooManyRequests(
            "too many login attempts; try again later".into(),
        ));
    }
    let row: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT id, password_hash FROM users WHERE lower(name) = lower(?) AND disabled_at IS NULL",
    )
    .bind(body.username.trim())
    .fetch_optional(&state.db)
    .await?;
    let Some((user_id, Some(hash))) = row else {
        return Err(ApiError::Unauthorized(
            "invalid username or password".into(),
        ));
    };
    if !password::verify_password(&hash, &body.password) {
        let _ = audit::record(
            &state.db,
            None,
            "auth.login_failed",
            Some(&user_id),
            json!({"ip": ip}),
        )
        .await;
        return Err(ApiError::Unauthorized(
            "invalid username or password".into(),
        ));
    }
    let name = body.device_name.as_deref().unwrap_or("Web Console");
    let (device_id, token) = create_web_device(&state, &user_id, name).await?;
    let _ = audit::record(
        &state.db,
        Some(&device_id),
        "auth.login",
        Some(&user_id),
        json!({"ip": ip}),
    )
    .await;
    sqlx::query("UPDATE devices SET last_seen_at = ? WHERE id = ?")
        .bind(now_iso())
        .bind(&device_id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({
        "device_id": device_id,
        "user_id": user_id,
        "token": token,
        "server_version": state.version,
    })))
}

pub async fn setup_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SetupPasswordRequest>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    if !state.rate_limiter.check_login(&ip) {
        return Err(ApiError::TooManyRequests(
            "too many attempts; try again later".into(),
        ));
    }
    password::validate(&body.password).map_err(|err| ApiError::BadRequest(err.into()))?;
    let claimed =
        sqlx::query("UPDATE users SET password_hash = ?, password_updated_at = ? WHERE id = (SELECT id FROM users WHERE disabled_at IS NULL ORDER BY created_at LIMIT 1) AND password_hash IS NULL AND NOT EXISTS (SELECT 1 FROM users WHERE disabled_at IS NULL AND password_hash IS NOT NULL)")
            .bind(password::hash_password(&body.password))
            .bind(now_iso())
            .execute(&state.db)
            .await?;
    if claimed.rows_affected() != 1 {
        return Err(ApiError::Conflict("password is already set".into()));
    }
    let _ = audit::record(
        &state.db,
        None,
        "auth.password_set",
        None,
        json!({"ip": ip}),
    )
    .await;
    let username: String = sqlx::query_scalar(
        "SELECT name FROM users WHERE disabled_at IS NULL ORDER BY created_at LIMIT 1",
    )
    .fetch_one(&state.db)
    .await?;
    Ok(Json(json!({ "ok": true, "username": username })))
}

pub async fn change_password(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<ChangePasswordRequest>,
) -> ApiResult<Json<Value>> {
    let current: Option<Option<String>> =
        sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?")
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    let Some(Some(hash)) = current else {
        return Err(ApiError::BadRequest("password is not set".into()));
    };
    if !password::verify_password(&hash, &body.current) {
        return Err(ApiError::BadRequest("current password is wrong".into()));
    }
    password::validate(&body.new).map_err(|err| ApiError::BadRequest(err.into()))?;
    sqlx::query("UPDATE users SET password_hash = ?, password_updated_at = ? WHERE id = ?")
        .bind(password::hash_password(&body.new))
        .bind(now_iso())
        .bind(&device.user_id)
        .execute(&state.db)
        .await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "auth.password_changed",
        Some(&device.user_id),
        json!({}),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn pair(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PairRequest>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    if !state.rate_limiter.check_pair(&ip) {
        let _ = audit::record(
            &state.db,
            None,
            "pairing.rate_limited",
            Some(&ip),
            json!({}),
        )
        .await;
        return Err(ApiError::TooManyRequests(
            "too many pairing attempts; try again later".into(),
        ));
    }
    let (device, token) =
        consume_pairing_code(&state.db, &body.code, &body.device_name, &body.platform).await?;
    Ok(Json(json!({
        "device_id": device.id,
        "user_id": device.user_id,
        "token": token,
        "server_version": state.version,
    })))
}

pub async fn me(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let user: Option<(String, String, Option<String>, String)> =
        sqlx::query_as("SELECT id, name, email, role FROM users WHERE id = ?")
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    let Some((user_id, user_name, email, role)) = user else {
        return Err(ApiError::Unauthorized("user is disabled or missing".into()));
    };
    Ok(Json(json!({
        "device_id": device.id,
        "user": {
            "id": user_id,
            "name": user_name,
            "email": email,
            "role": role,
        },
        "name": device.name,
        "platform": device.platform,
        "created_at": device.created_at,
        "last_seen_at": device.last_seen_at,
    })))
}

pub async fn list_devices(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let rows: Vec<Device> =
        sqlx::query_as("SELECT * FROM devices WHERE user_id = ? ORDER BY created_at DESC")
            .bind(&device.user_id)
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

pub async fn rotate_device_token(
    State(state): State<AppState>,
    axum::extract::Path(device_id): axum::extract::Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let token = new_token();
    let result = sqlx::query(
        "UPDATE devices SET token_hash = ?, last_seen_at = ? WHERE id = ? AND user_id = ? AND revoked_at IS NULL",
    )
    .bind(crate::auth::hash_token(&token))
    .bind(now_iso())
    .bind(&device_id)
    .bind(&device.user_id)
    .execute(&state.db)
    .await?;
    if result.rows_affected() != 1 {
        return Err(ApiError::NotFound("device not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "device.token_rotated",
        Some(&device_id),
        json!({}),
    )
    .await;
    Ok(Json(json!({"device_id": device_id, "token": token})))
}

pub async fn revoke_device(
    State(state): State<AppState>,
    axum::extract::Path(device_id): axum::extract::Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT id FROM devices WHERE id = ? AND user_id = ?")
            .bind(&device_id)
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    if row.is_none() {
        return Err(ApiError::NotFound("device not found".into()));
    }
    let revoked = now_iso();
    sqlx::query("UPDATE devices SET revoked_at = ? WHERE id = ? AND user_id = ?")
        .bind(&revoked)
        .bind(&device_id)
        .bind(&device.user_id)
        .execute(&state.db)
        .await?;
    let _ = sqlx::query(
        "INSERT INTO audit_log(device_id, user_id, action, target, created_at) VALUES(?, ?, 'device.revoked', ?, ?)",
    )
    .bind(&device.id)
    .bind(&device.user_id)
    .bind(&device_id)
    .bind(&revoked)
    .execute(&state.db)
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

fn client_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-real-ip")
        .or_else(|| headers.get("x-forwarded-for"))
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("unknown")
        .to_string()
}

pub async fn create_code(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let code = create_pairing_code_for_user(&state.db, &device.user_id, 10).await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "pairing.code_created",
        None,
        json!({}),
    )
    .await;
    Ok(Json(json!({ "code": code, "expires_in": 600 })))
}
