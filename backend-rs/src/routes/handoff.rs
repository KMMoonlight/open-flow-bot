use crate::{
    auth::Device,
    db::handoff::{self as store, BrowserLogin},
    error::ApiResult,
    services::handoff::{self, BrowserOperation, BrowserView},
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
};
pub async fn control(
    State(s): State<AppState>,
    d: Device,
    Path(tid): Path<String>,
    Json(op): Json<BrowserOperation>,
) -> ApiResult<(HeaderMap, Json<BrowserView>)> {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok((headers, Json(handoff::operate(&s, &d, &tid, op).await?)))
}
pub async fn list(State(s): State<AppState>, d: Device) -> ApiResult<Json<Vec<BrowserLogin>>> {
    store::expire(&s.db).await?;
    Ok(Json(store::list(&s.db, &d.user_id).await?))
}
pub async fn forget(
    State(s): State<AppState>,
    d: Device,
    Path(cid): Path<String>,
) -> ApiResult<StatusCode> {
    handoff::forget(&s, &d, &cid).await?;
    Ok(StatusCode::NO_CONTENT)
}

use crate::db::browser_places::{self as places, BrowserPlaces, PlaceChange};
#[derive(serde::Deserialize)]
pub struct Filter {
    conversation_id: Option<String>,
}
pub async fn environments(
    State(s): State<AppState>,
    d: Device,
    axum::extract::Query(q): axum::extract::Query<Filter>,
) -> ApiResult<(HeaderMap, Json<BrowserPlaces>)> {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok((
        headers,
        Json(places::list(&s.db, &s.config, &d, q.conversation_id.as_deref()).await?),
    ))
}
pub async fn change(
    State(s): State<AppState>,
    d: Device,
    Json(input): Json<PlaceChange>,
) -> ApiResult<StatusCode> {
    handoff::change_place(&s, &d, input).await?;
    Ok(StatusCode::NO_CONTENT)
}
