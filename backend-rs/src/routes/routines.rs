use crate::{
    auth::Device,
    db::{
        self,
        jobs::{EventPlan, JobGap},
    },
    error::{ApiError, ApiResult},
    services::{jobs, schedules, settings},
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, State},
};
use chrono::Utc;

#[derive(serde::Serialize, ts_rs::TS)]
pub struct ConversationRoutines {
    pub jobs: Vec<jobs::JobResponse>,
    pub events: Vec<EventPlan>,
    pub gaps: Vec<JobGap>,
    pub scheduler: bool,
    pub paused: bool,
    pub approval: String,
}

pub async fn list(
    State(s): State<AppState>,
    d: Device,
    Path(id): Path<String>,
) -> ApiResult<Json<ConversationRoutines>> {
    let u = &d.user_id;
    let b = db::conversations::bot_id(&s.db, &id, u)
        .await?
        .ok_or_else(|| ApiError::NotFound("请选择自己的对话".into()))?;
    let cfg = settings::load_layers(&s.db, u, &b).await?.merged;
    let enabled = cfg
        .raw("approval_enabled")
        .map(|v| settings::parse_bool(v, s.config.approval_enabled))
        .unwrap_or(s.config.approval_enabled);
    let approval = if enabled {
        cfg.raw("approval_mode").unwrap_or(&s.config.approval_mode)
    } else {
        "off"
    }
    .into();
    let jobs = db::jobs::list_for_user(&s.db, u)
        .await?
        .iter()
        .filter(|r| r.conversation_id.as_ref() == Some(&id) && r.bot_id == b && r.command.is_none())
        .map(jobs::JobResponse::from)
        .collect();
    Ok(Json(ConversationRoutines {
        jobs,
        events: db::jobs::event_plans(&s.db, u, &id).await?,
        gaps: db::jobs::gaps(&s.db, u, &id).await?,
        scheduler: s.config.scheduler_enabled,
        paused: settings::scheduler_paused(&s.db, u).await?,
        approval,
    }))
}

#[derive(serde::Deserialize)]
pub struct ScheduleInput {
    schedule: String,
    timezone: String,
}
#[derive(serde::Serialize, ts_rs::TS)]
pub struct RoutinePreview {
    pub next_run_at: String,
}
pub async fn preview(
    _: Device,
    Json(body): Json<ScheduleInput>,
) -> ApiResult<Json<RoutinePreview>> {
    let fail =
        |_: schedules::ScheduleError| ApiError::BadRequest("请核对时间、时区和重复规则".into());
    let parsed = schedules::parse_schedule(&body.schedule, &body.timezone).map_err(fail)?;
    let next = schedules::next_run(&parsed, &body.timezone, Utc::now())
        .map_err(fail)?
        .ok_or_else(|| ApiError::BadRequest("请选择将来的时间".into()))?;
    Ok(Json(RoutinePreview {
        next_run_at: next.to_rfc3339(),
    }))
}

#[derive(serde::Deserialize)]
pub struct Acknowledge {
    through_at: String,
}
pub async fn acknowledge(
    State(s): State<AppState>,
    d: Device,
    Path(id): Path<String>,
    Json(body): Json<Acknowledge>,
) -> ApiResult<axum::http::StatusCode> {
    if !db::jobs::acknowledge(&s.db, &d.user_id, &id, &body.through_at).await? {
        return Err(ApiError::Conflict("请刷新查看最新时段".into()));
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}
