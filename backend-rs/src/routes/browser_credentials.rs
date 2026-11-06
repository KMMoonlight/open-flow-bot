use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::json;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::browser_credentials::{self, BrowserCredential};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct CredentialPut {
    site: String,
    #[serde(default)]
    username: String,
    password: String,
    username_selector: Option<String>,
    password_selector: Option<String>,
}

#[derive(Deserialize)]
pub struct SiteQuery {
    site: String,
}

fn vault(state: &AppState) -> Result<(), ApiError> {
    if !state.secrets.enabled() {
        return Err(ApiError::ServiceUnavailable(
            "secret vault is disabled; set SECRETS_KEY".into(),
        ));
    }
    Ok(())
}

/// 浏览器凭据列表。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct BrowserCredentialList {
    pub credentials: Vec<browser_credentials::BrowserCredentialView>,
}

/// 删除回执（删不到会直接 404，所以成功时恒为 true）。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct BrowserCredentialDeleted {
    pub deleted: bool,
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<BrowserCredentialList>> {
    vault(&state)?;
    let credentials = browser_credentials::list(&state.secrets, &device.user_id)
        .await
        .map_err(ApiError::Internal)?;
    Ok(Json(BrowserCredentialList { credentials }))
}

pub async fn put(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<CredentialPut>,
) -> ApiResult<Json<browser_credentials::BrowserCredentialView>> {
    vault(&state)?;
    let saved = browser_credentials::save(
        &state.secrets,
        &device.user_id,
        BrowserCredential {
            site: body.site,
            username: body.username,
            password: body.password,
            scheme: None,
            port: None,
            username_selector: body.username_selector,
            password_selector: body.password_selector,
        },
    )
    .await
    .map_err(ApiError::BadRequest)?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "browser.credential_saved",
        Some(&saved.site),
        serde_json::json!({"site": saved.site}),
    )
    .await;
    Ok(Json(saved))
}

pub async fn delete(
    State(state): State<AppState>,
    Query(query): Query<SiteQuery>,
    device: Device,
) -> ApiResult<Json<BrowserCredentialDeleted>> {
    vault(&state)?;
    let deleted = browser_credentials::delete(&state.secrets, &device.user_id, &query.site)
        .await
        .map_err(ApiError::BadRequest)?;
    if !deleted {
        return Err(ApiError::NotFound("browser credential not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "browser.credential_deleted",
        Some(&query.site),
        json!({"site": query.site}),
    )
    .await;
    Ok(Json(BrowserCredentialDeleted { deleted }))
}
