use crate::auth::Device;
use crate::db::{self, models::TurnInstruction};
use crate::error::{ApiError, ApiResult};
use crate::services::instructions::{self, NewInstruction};
use crate::state::AppState;
use axum::{
    Json,
    extract::{Path, Query, State},
};

#[derive(serde::Serialize, ts_rs::TS)]
pub struct InstructionPage {
    pub enabled: bool,
    pub items: Vec<TurnInstruction>,
    pub next_before_seq: Option<i64>,
    pub has_older_issues: bool,
}

#[derive(serde::Deserialize)]
pub struct PageQuery {
    before_seq: Option<i64>,
}

pub async fn add(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(input): Json<NewInstruction>,
) -> ApiResult<Json<TurnInstruction>> {
    Ok(Json(
        instructions::submit(&state, &device.user_id, &id, input).await?,
    ))
}

pub async fn for_turn(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
) -> ApiResult<Json<InstructionPage>> {
    let user = &device.user_id;
    db::turns::get_for_user(&state.db, &id, user)
        .await?
        .ok_or_else(|| ApiError::NotFound("请从任务列表重新选择任务".into()))?;
    let items = db::instructions::for_turn(&state.db, user, &id).await?;
    Ok(Json(InstructionPage {
        enabled: state.config.instructions_for(user),
        items,
        next_before_seq: None,
        has_older_issues: false,
    }))
}

pub async fn for_conversation(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Query(query): Query<PageQuery>,
) -> ApiResult<Json<InstructionPage>> {
    const PAGE: usize = 40;
    let user = &device.user_id;
    if !db::conversations::exists(&state.db, &id, user).await? {
        return Err(ApiError::NotFound("请从会话列表重新选择会话".into()));
    }
    let mut items = db::instructions::for_conversation(
        &state.db,
        user,
        &id,
        query.before_seq.unwrap_or(i64::MAX),
        PAGE as i64 + 1,
    )
    .await?;
    let next_before_seq = (items.len() > PAGE).then(|| items[PAGE - 1].seq);
    let has_older_issues = match next_before_seq {
        Some(before) => db::instructions::has_older_issues(&state.db, user, &id, before).await?,
        None => false,
    };
    items.truncate(PAGE);
    items.reverse();
    Ok(Json(InstructionPage {
        enabled: state.config.instructions_for(user),
        items,
        next_before_seq,
        has_older_issues,
    }))
}
