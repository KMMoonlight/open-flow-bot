use crate::{
    auth::Device,
    db::transfers::{self, TransferRequest, TransferredDraft, Transfers},
    error::ApiResult,
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
};
fn private() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers
}
pub async fn list(State(s): State<AppState>, d: Device) -> ApiResult<(HeaderMap, Json<Transfers>)> {
    Ok((private(), Json(transfers::list(&s, &d).await?)))
}
pub async fn save(
    State(s): State<AppState>,
    d: Device,
    Json(v): Json<TransferRequest>,
) -> ApiResult<StatusCode> {
    transfers::save(&s, &d, v).await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn take(
    State(s): State<AppState>,
    d: Device,
    Path(id): Path<String>,
) -> ApiResult<(HeaderMap, Json<TransferredDraft>)> {
    Ok((private(), Json(transfers::take(&s, &d, &id).await?)))
}
pub async fn remove(
    State(s): State<AppState>,
    d: Device,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    transfers::remove(&s.db, &d, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}
