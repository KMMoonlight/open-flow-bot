use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::Deserialize;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::conversation_queue::{self, Change, Input, QueueError, QueueResponse};
use crate::state::AppState;

pub async fn resolve_draft(
    State(state): State<AppState>,
    device: Device,
    Json(input): Json<conversation_queue::DraftLookup>,
) -> ApiResult<Json<conversation_queue::DraftStatus>> {
    Ok(Json(
        conversation_queue::resolve_draft(&state, &device.user_id, input).await?,
    ))
}

impl From<QueueError> for ApiError {
    fn from(value: QueueError) -> Self {
        match value {
            QueueError::Missing => Self::NotFound("请刷新会话和待发列表".into()),
            QueueError::Invalid(reason) => Self::BadRequest(reason.into()),
            QueueError::Conflict(reason) => Self::Conflict(reason),
            QueueError::Dispatched(turn) => Self::QueueItemDispatched(turn),
            QueueError::Disabled => Self::Forbidden("管理员启用排队后即可添加待发消息".into()),
            QueueError::Full => Self::TooManyRequests("每个会话最多保留 20 条待发消息".into()),
            QueueError::CapacityBudget | QueueError::Capacity(_) => {
                Self::TooManyRequests(value.to_string())
            }
            QueueError::Storage(e) => Self::from(e),
        }
    }
}

#[derive(Deserialize)]
pub struct Revision {
    revision: i64,
}

#[derive(Deserialize)]
pub struct Selection {
    pub choice: Option<crate::services::model_choices::ModelChoice>,
}

#[derive(Deserialize)]
pub struct Edit {
    selection: Option<Selection>,
    revision: i64,
    text: String,
    attachments: Vec<String>,
}

#[derive(Deserialize)]
pub struct Order {
    revision: i64,
    ids: Vec<String>,
}

pub async fn list(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
) -> ApiResult<Json<QueueResponse>> {
    Ok(Json(
        conversation_queue::get(&state, &device.user_id, &id).await?,
    ))
}

async fn apply(
    state: AppState,
    id: String,
    device: Device,
    change: Change,
) -> ApiResult<Json<QueueResponse>> {
    Ok(Json(
        conversation_queue::mutate(&state, &device.user_id, &id, change).await?,
    ))
}

pub async fn add(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(body): Json<Input>,
) -> ApiResult<Json<QueueResponse>> {
    apply(state, id, device, Change::Add(body)).await
}

pub async fn edit(
    State(state): State<AppState>,
    Path((conversation, id)): Path<(String, String)>,
    device: Device,
    Json(body): Json<Edit>,
) -> ApiResult<Json<QueueResponse>> {
    apply(
        state,
        conversation,
        device,
        Change::Edit {
            id,
            text: body.text,
            revision: body.revision,
            attachments: body.attachments,
            selection: body.selection,
        },
    )
    .await
}

pub async fn withdraw(
    State(state): State<AppState>,
    Path((conversation, id)): Path<(String, String)>,
    device: Device,
    Query(body): Query<Revision>,
) -> ApiResult<Json<QueueResponse>> {
    apply(
        state,
        conversation,
        device,
        Change::Withdraw {
            id,
            revision: body.revision,
        },
    )
    .await
}

pub async fn clear(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Query(body): Query<Revision>,
) -> ApiResult<Json<QueueResponse>> {
    apply(state, id, device, Change::Clear(body.revision)).await
}

pub async fn reorder(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(body): Json<Order>,
) -> ApiResult<Json<QueueResponse>> {
    apply(
        state,
        id,
        device,
        Change::Reorder {
            ids: body.ids,
            revision: body.revision,
        },
    )
    .await
}

pub async fn pause(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(body): Json<Revision>,
) -> ApiResult<Json<QueueResponse>> {
    apply(state, id, device, Change::Pause(body.revision)).await
}

pub async fn resume(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(body): Json<Revision>,
) -> ApiResult<Json<QueueResponse>> {
    apply(state, id, device, Change::Resume(body.revision)).await
}

pub async fn redirect(
    State(s): State<AppState>,
    Path((conversation, id)): Path<(String, String)>,
    d: Device,
    Json(input): Json<conversation_queue::Redirect>,
) -> ApiResult<Json<crate::db::models::TurnInstruction>> {
    Ok(Json(
        conversation_queue::redirect(&s, &d.user_id, &conversation, &id, input).await?,
    ))
}
