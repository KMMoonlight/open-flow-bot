use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::notifications;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    unread: bool,
    bot_id: Option<String>,
    #[serde(default = "default_limit")]
    limit: i64,
    #[serde(default)]
    offset: i64,
}

fn default_limit() -> i64 {
    50
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct NotificationList {
    pub entries: Vec<crate::services::notifications::NotificationResponse>,
    pub unread_count: i64,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct UnreadCount {
    pub unread_count: i64,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ReadAllResult {
    pub updated: u64,
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<NotificationList>> {
    let entries = notifications::list(
        &state.db,
        &device.user_id,
        query.unread,
        query.bot_id.as_deref(),
        query.limit.clamp(1, 200),
        query.offset.max(0),
    )
    .await?;
    let unread_count = notifications::unread_count(&state.db, &device.user_id).await?;
    Ok(Json(NotificationList {
        entries: entries.iter().map(notifications::serialize).collect(),
        unread_count,
    }))
}

pub async fn unread_count(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<UnreadCount>> {
    let count = notifications::unread_count(&state.db, &device.user_id).await?;
    Ok(Json(UnreadCount {
        unread_count: count,
    }))
}

pub async fn read(
    State(state): State<AppState>,
    Path(notification_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    if !notifications::mark_read(&state.db, &device.user_id, &notification_id).await? {
        let exists = notifications::get(&state.db, &device.user_id, &notification_id).await?;
        if exists.is_none() {
            return Err(ApiError::NotFound("notification not found".into()));
        }
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn read_all(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<ReadAllResult>> {
    let updated = notifications::mark_all_read(&state.db, &device.user_id).await?;
    Ok(Json(ReadAllResult { updated }))
}

pub async fn unread(
    State(state): State<AppState>,
    Path(notification_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    if !notifications::mark_unread(&state.db, &device.user_id, &notification_id).await? {
        let exists = notifications::get(&state.db, &device.user_id, &notification_id).await?;
        if exists.is_none() {
            return Err(ApiError::NotFound("notification not found".into()));
        }
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn delete(
    State(state): State<AppState>,
    Path(notification_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    if !notifications::delete(&state.db, &device.user_id, &notification_id).await? {
        return Err(ApiError::NotFound("notification not found".into()));
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityRead {
    #[serde(default)]
    seen: Vec<String>,
    #[serde(default)]
    viewing: Vec<String>,
    tab: Option<String>,
    visible: Option<bool>,
    received: Option<i64>,
    #[serde(default)]
    decisions: bool,
}

#[derive(serde::Serialize, ts_rs::TS)]
pub struct ActivityFeed {
    pub items: Vec<crate::db::activity::ActivityItem>,
    pub conversation_unread: Vec<crate::db::notifications::ConversationUnread>,
    pub unread: i64,
    pub target: Option<crate::db::activity::ActivityItem>,
    pub decisions: Option<i64>,
}

pub async fn activity(
    State(state): State<AppState>,
    device: Device,
    Json(input): Json<ActivityRead>,
) -> ApiResult<Json<ActivityFeed>> {
    use crate::db::activity;
    if [&input.seen, &input.viewing]
        .iter()
        .any(|ids| ids.len() > 100 || ids.iter().any(|id| id.is_empty() || id.len() > 128))
        || input.tab.is_some() != input.visible.is_some()
        || input
            .tab
            .as_ref()
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_err())
    {
        return Err(ApiError::BadRequest("请核对阅读记录".into()));
    }
    let user = &device.user_id;
    if let (Some(tab), Some(visible)) = (input.tab, input.visible)
        && state.config.permits("web_push", user)
    {
        activity::visibility(&state.db, &device, &tab, visible).await?;
    }
    if !input.seen.is_empty() {
        activity::acknowledge(&state.db, user, &input.seen).await?;
    }
    let target = if let Some(received) = input.received
        && state.config.permits("web_push", user)
    {
        activity::pushed(&state.db, &device, received).await?
    } else {
        None
    };
    let items = activity::unread(&state.db, user, &input.viewing).await?;
    let conversation_unread =
        crate::db::notifications::conversation_unread(&state.db, user).await?;
    let unread = notifications::unread_count(&state.db, user).await?;
    let decisions = if input.decisions && state.config.executions_for(user) {
        let occupied = state.browser_control.occupied(&device).await;
        Some(
            crate::db::executions::decisions(
                &state.db,
                &state.config,
                &device,
                false,
                &occupied,
                1,
                0,
            )
            .await?
            .first()
            .map(|x| x.total)
            .unwrap_or_default(),
        )
    } else {
        None
    };
    Ok(Json(ActivityFeed {
        items,
        conversation_unread,
        unread,
        target,
        decisions,
    }))
}
