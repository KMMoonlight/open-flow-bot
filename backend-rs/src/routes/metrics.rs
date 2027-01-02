use axum::Json;
use axum::extract::{Query, State};

use crate::auth::{Admin, Device};
use crate::db::metrics::AdminUsage;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(serde::Deserialize)]
pub struct UsageQuery {
    days: Option<u8>,
    #[serde(default)]
    all: bool,
}

pub async fn admin_usage(
    State(state): State<AppState>,
    _admin: Admin,
    Query(query): Query<UsageQuery>,
) -> ApiResult<Json<AdminUsage>> {
    let today = chrono::Utc::now().date_naive();
    if query.all {
        if query.days.is_some() {
            return Err(ApiError::BadRequest("请单独使用 all=true".into()));
        }
        return Ok(Json(
            crate::db::metrics::gateway_usage_all(&state.db, today).await?,
        ));
    }
    let days = query.days.unwrap_or(7);
    if !matches!(days, 7 | 30) {
        return Err(ApiError::BadRequest("请选择近 7 天或近 30 天".into()));
    }
    let usage = crate::db::metrics::admin_usage(&state.db, today, days).await?;
    Ok(Json(usage))
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct MetricsSummary {
    pub server_time: String,
    pub version: String,
    pub uptime_seconds: u64,
    pub devices_active: i64,
    pub conversations: i64,
    pub messages: i64,
    pub turns: i64,
    pub approvals_pending: i64,
    pub jobs_enabled: i64,
    pub subagent_runs: i64,
    pub mcp_servers: i64,
    pub total_tokens: i64,
    pub total_cost_usd: f64,
    pub audit_events: i64,
}

pub async fn metrics(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<MetricsSummary>> {
    let counts = crate::db::metrics::user_counts(&state.db, &device.user_id).await?;
    Ok(Json(MetricsSummary {
        server_time: now_iso(),
        version: state.version.to_string(),
        uptime_seconds: state.started_at.elapsed().as_secs(),
        devices_active: counts.devices_active,
        conversations: counts.conversations,
        messages: counts.messages,
        turns: counts.turns,
        approvals_pending: counts.approvals_pending,
        jobs_enabled: counts.jobs_enabled,
        subagent_runs: counts.subagent_runs,
        mcp_servers: counts.mcp_servers,
        total_tokens: counts.total_tokens,
        total_cost_usd: counts.total_cost_usd,
        audit_events: counts.audit_events,
    }))
}
