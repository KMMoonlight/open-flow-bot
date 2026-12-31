use crate::{
    auth::Device,
    error::{ApiError, ApiResult},
    services::inspection::{self, CheckFile, DocumentCheck},
    state::AppState,
};
use axum::{
    Json,
    extract::{Query, State},
    response::Response,
};

pub async fn check(
    State(s): State<AppState>,
    d: Device,
    Json(body): Json<CheckFile>,
) -> ApiResult<Json<DocumentCheck>> {
    Ok(Json(inspection::check(&s, &d.user_id, &body).await?))
}
pub async fn download(
    State(s): State<AppState>,
    d: Device,
    Query(source): Query<CheckFile>,
) -> ApiResult<Response> {
    if source.sha256.is_none() {
        return Err(ApiError::BadRequest("请选择已检查的版本".into()));
    }
    let (name, data) = inspection::original(&s, &d.user_id, &source).await?;
    super::review::attachment(name, data)
}
