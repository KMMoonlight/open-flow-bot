use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::json;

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

/// 首次启动引导状态。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SetupStatus {
    pub needs_setup: bool,
    pub needs_pairing: bool,
    pub needs_password: bool,
    pub users: i64,
    pub devices: i64,
}

/// 登录 / 配对成功后的凭据。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct AuthResult {
    pub device_id: String,
    pub user_id: String,
    /// bearer token 明文，**只在这里回一次**（库里只存哈希）。
    pub token: String,
    pub server_version: String,
}

/// 通用"做成了"回执。带可选附件的用具体结构体，不要往这里加字段。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct OkResponse {
    pub ok: bool,
}

/// 首启设置密码的结果（附带用户名，界面用来提示"用哪个账号登录"）。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct PasswordSetResult {
    pub ok: bool,
    pub username: String,
}

/// 当前设备与所属用户。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct MeResponse {
    pub device_id: String,
    pub user: MeUser,
    pub name: String,
    pub platform: String,
    pub created_at: String,
    pub last_seen_at: Option<String>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct MeUser {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub role: String,
}

/// 设备列表项。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct DeviceResponse {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub created_at: String,
    pub last_seen_at: Option<String>,
    pub revoked_at: Option<String>,
    /// 是否注册了推送令牌（不暴露令牌本身）。
    pub has_push: bool,
}

/// 轮换设备令牌的结果。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct RotateTokenResult {
    pub device_id: String,
    pub token: String,
}

/// 配对码。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct PairingCode {
    pub code: String,
    pub expires_in: i64,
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

pub async fn setup_status(State(state): State<AppState>) -> ApiResult<Json<SetupStatus>> {
    let users = crate::db::users::count_active(&state.db).await?;
    let with_password = crate::db::users::count_with_password(&state.db).await?;
    let devices = crate::db::devices::count_active(&state.db).await?;
    Ok(Json(SetupStatus {
        needs_setup: users == 0,
        needs_pairing: devices == 0,
        needs_password: with_password == 0 && users > 0,
        users,
        devices,
    }))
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
) -> ApiResult<Json<AuthResult>> {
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
    Ok(Json(AuthResult {
        device_id: device_id.to_string(),
        user_id: user_id.to_string(),
        token,
        server_version: state.version.to_string(),
    }))
}

pub async fn setup_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SetupPasswordRequest>,
) -> ApiResult<Json<PasswordSetResult>> {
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
    Ok(Json(PasswordSetResult { ok: true, username }))
}

pub async fn change_password(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<ChangePasswordRequest>,
) -> ApiResult<Json<OkResponse>> {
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
    Ok(Json(OkResponse { ok: true }))
}

pub async fn pair(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PairRequest>,
) -> ApiResult<Json<AuthResult>> {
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
    Ok(Json(AuthResult {
        device_id: device.id.clone(),
        user_id: device.user_id.clone(),
        token,
        server_version: state.version.to_string(),
    }))
}

pub async fn me(State(state): State<AppState>, device: Device) -> ApiResult<Json<MeResponse>> {
    let user = crate::db::users::profile(&state.db, &device.user_id).await?;
    let Some((user_id, user_name, email, role)) = user else {
        return Err(ApiError::Unauthorized("user is disabled or missing".into()));
    };
    Ok(Json(MeResponse {
        device_id: device.id,
        user: MeUser {
            id: user_id,
            name: user_name,
            email,
            role,
        },
        name: device.name,
        platform: device.platform,
        created_at: device.created_at,
        last_seen_at: device.last_seen_at,
    }))
}

pub async fn list_devices(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<Vec<DeviceResponse>>> {
    let rows = crate::db::devices::list_for_user(&state.db, &device.user_id).await?;
    let items: Vec<DeviceResponse> = rows
        .into_iter()
        .map(|row| DeviceResponse {
            id: row.id,
            name: row.name,
            platform: row.platform,
            created_at: row.created_at,
            last_seen_at: row.last_seen_at,
            revoked_at: row.revoked_at,
            has_push: row.push_token.is_some(),
        })
        .collect();
    Ok(Json(items))
}

pub async fn rotate_device_token(
    State(state): State<AppState>,
    axum::extract::Path(device_id): axum::extract::Path<String>,
    device: Device,
) -> ApiResult<Json<RotateTokenResult>> {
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
    Ok(Json(RotateTokenResult { device_id, token }))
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

pub async fn create_code(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<PairingCode>> {
    let code = create_pairing_code_for_user(&state.db, &device.user_id, 10).await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "pairing.code_created",
        None,
        json!({}),
    )
    .await;
    Ok(Json(PairingCode {
        code,
        expires_in: 600,
    }))
}
