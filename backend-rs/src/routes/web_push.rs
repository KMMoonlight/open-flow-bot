use crate::{
    auth::Device,
    error::ApiResult,
    services::web_push::{self, WebPushChange, WebPushView},
    state::AppState,
};
use axum::{Json, extract::State};
pub async fn view(State(s): State<AppState>, d: Device) -> ApiResult<Json<WebPushView>> {
    Ok(Json(web_push::view(&s, &d).await?))
}
pub async fn change(
    State(s): State<AppState>,
    d: Device,
    Json(body): Json<WebPushChange>,
) -> ApiResult<Json<WebPushView>> {
    Ok(Json(web_push::change(&s, &d, body).await?))
}
