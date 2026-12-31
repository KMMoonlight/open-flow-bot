use crate::{
    auth::Device,
    error::{ApiError, ApiResult},
    services::review::{self, ReviewLink, ReviewText, Revision, TaskReview},
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

pub async fn page(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
) -> ApiResult<Json<TaskReview>> {
    Ok(Json(review::page(&state, &device.user_id, &id).await?))
}

#[derive(serde::Deserialize)]
pub struct FileQuery {
    #[serde(default)]
    diff: bool,
}
pub async fn file(
    State(state): State<AppState>,
    Path((id, key)): Path<(String, String)>,
    device: Device,
    Query(query): Query<FileQuery>,
) -> ApiResult<Json<ReviewText>> {
    Ok(Json(
        review::text(&state, &device.user_id, &id, &key, query.diff).await?,
    ))
}
pub async fn download(
    State(state): State<AppState>,
    Path((id, key)): Path<(String, String)>,
    device: Device,
) -> ApiResult<Response> {
    let (name, body) = review::download(&state, &device.user_id, &id, &key).await?;
    attachment(name, body)
}
pub(super) fn attachment(name: String, body: Vec<u8>) -> ApiResult<Response> {
    let disposition = format!(
        "attachment; filename*=UTF-8''{}",
        super::files::percent_encode(&name)
    );
    let mut response = body.into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).map_err(ApiError::internal)?,
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptRequest {
    version: Option<String>,
}

pub async fn accept(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    body: Option<Json<AcceptRequest>>,
) -> ApiResult<Json<TaskReview>> {
    let version = body.as_ref().and_then(|v| v.version.as_deref());
    Ok(Json(review::accept(&state, &device, &id, version).await?))
}
pub async fn withdraw(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(body): Json<review::Signoff>,
) -> ApiResult<Json<TaskReview>> {
    Ok(Json(
        review::withdraw(&state, &device, &id, &body.version).await?,
    ))
}
pub async fn revise(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(request): Json<Revision>,
) -> ApiResult<(StatusCode, Json<ReviewLink>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(review::revise(&state, &device, &id, request).await?),
    ))
}
