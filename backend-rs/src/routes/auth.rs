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
    let users = crate::db::users::count_active(&state.db).await?;
    let with_password = crate::db::users::count_with_password(&state.db).await?;
    let devices = crate::db::devices::count_active(&state.db).await?;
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
    crate::db::devices::create(
        &state.db,
        &device_id,
        user_id,
        device_name.trim(),
        "web",
        &crate::auth::hash_token(&token),
        &created,
    )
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
    let row = crate::db::users::find_by_name(&state.db, body.username.trim()).await?;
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
    crate::db::devices::touch(&state.db, &device_id, &now_iso()).await?;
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
    let claimed = crate::db::users::claim_initial_password(
        &state.db,
        &password::hash_password(&body.password),
        &now_iso(),
    )
    .await?;
    if !claimed {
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
    let username = crate::db::users::first_active_name(&state.db)
        .await?
        .ok_or_else(|| ApiError::Internal("no active user".into()))?;
    Ok(Json(json!({ "ok": true, "username": username })))
}

pub async fn change_password(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<ChangePasswordRequest>,
) -> ApiResult<Json<Value>> {
    let current = crate::db::users::password_hash(&state.db, &device.user_id).await?;
    let Some(Some(hash)) = current else {
        return Err(ApiError::BadRequest("password is not set".into()));
    };
    if !password::verify_password(&hash, &body.current) {
        return Err(ApiError::BadRequest("current password is wrong".into()));
    }
    password::validate(&body.new).map_err(|err| ApiError::BadRequest(err.into()))?;
    crate::db::users::set_password(
        &state.db,
        &device.user_id,
        &password::hash_password(&body.new),
        &now_iso(),
    )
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
    let user = crate::db::users::profile(&state.db, &device.user_id).await?;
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
    let rows = crate::db::devices::list_for_user(&state.db, &device.user_id).await?;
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
    let rotated = crate::db::devices::rotate_token(
        &state.db,
        &device_id,
        &device.user_id,
        &crate::auth::hash_token(&token),
        &now_iso(),
    )
    .await?;
    if !rotated {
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
    let revoked = now_iso();
    if !crate::db::devices::revoke(&state.db, &device_id, &device.user_id, &revoked).await? {
        return Err(ApiError::NotFound("device not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "device.revoked",
        Some(&device_id),
        json!({}),
    )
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
