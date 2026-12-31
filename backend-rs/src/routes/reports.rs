use crate::{
    auth::Device,
    db::reports::{self, ReportCenter, ReportDraft, ReportLink, ReportPlan, ReportSchedule},
    error::{ApiError, ApiResult},
    services::reports::{Context, DraftChange, LinkChange, PlanChange, SchedulePreview},
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, Query, State},
};

pub async fn center(State(s): State<AppState>, d: Device) -> ApiResult<Json<ReportCenter>> {
    let mut center = reports::center(&s.db, &d.user_id).await?;
    if s.config.permits("webdav_documents", &d.user_id) {
        center.documents = crate::services::reports::documents::root()
            .ok()
            .map(|url| url.to_string());
    }
    Ok(Json(center))
}
pub async fn connection(
    State(s): State<AppState>,
    d: Device,
    Json(body): Json<LinkChange>,
) -> ApiResult<Json<ReportLink>> {
    Ok(Json(Context::from(&s).connection(&d, body).await?))
}
#[derive(serde::Deserialize)]
pub struct PreviewQuery {
    pub id: Option<String>,
}
pub async fn preview(
    Query(q): Query<PreviewQuery>,
    State(s): State<AppState>,
    d: Device,
    Json(body): Json<ReportSchedule>,
) -> ApiResult<Json<SchedulePreview>> {
    Ok(Json(
        Context::from(&s)
            .preview(&d.user_id, &body, q.id.as_deref())
            .await?,
    ))
}
pub async fn plan(
    State(s): State<AppState>,
    d: Device,
    Json(body): Json<PlanChange>,
) -> ApiResult<Json<ReportPlan>> {
    let ctx = Context::from(&s);
    Ok(Json(
        tokio::spawn(async move { ctx.plan(&d, body).await })
            .await
            .map_err(ApiError::internal)??,
    ))
}
pub async fn draft(
    State(s): State<AppState>,
    d: Device,
    Path(id): Path<String>,
    Json(body): Json<DraftChange>,
) -> ApiResult<Json<ReportDraft>> {
    let ctx = Context::from(&s);
    Ok(Json(
        tokio::spawn(async move { ctx.draft(&d, &id, body).await })
            .await
            .map_err(ApiError::internal)??,
    ))
}

use crate::services::reports::documents::{DocumentText, NewDocument, ReadDocument};
pub async fn new_document(
    State(s): State<AppState>,
    d: Device,
    Json(b): Json<NewDocument>,
) -> ApiResult<Json<ReportDraft>> {
    Ok(Json(Context::from(&s).new_document(&d, b).await?))
}
pub async fn read_document(
    State(s): State<AppState>,
    d: Device,
    Json(b): Json<ReadDocument>,
) -> ApiResult<Json<DocumentText>> {
    Ok(Json(Context::from(&s).read_document(&d, b).await?))
}
