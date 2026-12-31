use crate::{
    auth::Device,
    db::lookup::{self, Filters, LookupPage, SavedStatus},
    error::ApiResult,
    state::AppState,
};
use axum::{
    Json,
    extract::{Query, State},
};

pub async fn search(
    State(s): State<AppState>,
    d: Device,
    Query(f): Query<Filters>,
) -> ApiResult<Json<LookupPage>> {
    Ok(Json(lookup::lookup(&s, &d, f, "").await?))
}
pub async fn save(
    State(s): State<AppState>,
    d: Device,
    Json(b): Json<SavedStatus>,
) -> ApiResult<Json<SavedStatus>> {
    Ok(Json(lookup::save(&s, &d, b).await?))
}
