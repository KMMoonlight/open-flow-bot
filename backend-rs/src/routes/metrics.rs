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
        if !state.config.gateway_only || query.days.is_some() {
            return Err(ApiError::BadRequest(
                "全部用量仅限网关，请单独使用 all=true".into(),
            ));
        }
        return Ok(Json(
            crate::db::metrics::gateway_usage_all(&state.db, today).await?,
        ));
    }
    let days = query.days.unwrap_or(7);
    if !matches!(days, 7 | 30) {
        return Err(ApiError::BadRequest("请选择近 7 天或近 30 天".into()));
    }
    let usage =
        crate::db::metrics::admin_usage(&state.db, state.config.gateway_only, today, days).await?;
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

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct HealthStatus {
    pub status: String,
    pub time: String,
    pub version: String,
    pub database: bool,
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

pub async fn heartbeat(
    State(state): State<AppState>,
    _device: Device,
) -> ApiResult<Json<HealthStatus>> {
    let database = crate::db::metrics::ping(&state.db).await;
    Ok(Json(HealthStatus {
        status: if database { "ok" } else { "degraded" }.to_string(),
        time: now_iso(),
        version: state.version.to_string(),
        database,
    }))
}

pub async fn prometheus(
    State(state): State<AppState>,
    _device: Device,
) -> ApiResult<impl axum::response::IntoResponse> {
    let counts = crate::db::metrics::global_counts(&state.db).await?;
    let body = format!(
        "# HELP pa_uptime_seconds Process uptime.\n# TYPE pa_uptime_seconds gauge\npa_uptime_seconds {}\n\
         # HELP pa_users Active users.\n# TYPE pa_users gauge\npa_users {}\n\
         # HELP pa_devices Active devices.\n# TYPE pa_devices gauge\npa_devices {}\n\
         # HELP pa_conversations Conversations.\n# TYPE pa_conversations gauge\npa_conversations {}\n\
         # HELP pa_messages Messages.\n# TYPE pa_messages gauge\npa_messages {}\n\
         # HELP pa_turns Turns.\n# TYPE pa_turns counter\npa_turns {}\n\
         # HELP pa_running_turns Turns currently running.\n# TYPE pa_running_turns gauge\npa_running_turns {}\n\
         # HELP pa_approvals_pending Pending approvals.\n# TYPE pa_approvals_pending gauge\npa_approvals_pending {}\n\
         # HELP pa_jobs_enabled Enabled jobs.\n# TYPE pa_jobs_enabled gauge\npa_jobs_enabled {}\n\
         # HELP pa_tokens_total Estimated tokens.\n# TYPE pa_tokens_total counter\npa_tokens_total {}\n\
         # HELP pa_cost_usd_total Estimated cost in USD.\n# TYPE pa_cost_usd_total counter\npa_cost_usd_total {}\n\
         # HELP pa_audit_events Audit entries.\n# TYPE pa_audit_events counter\npa_audit_events {}\n",
        state.started_at.elapsed().as_secs(),
        counts.users,
        counts.devices_active,
        counts.conversations,
        counts.messages,
        counts.turns,
        counts.running_turns,
        counts.approvals_pending,
        counts.jobs_enabled,
        counts.total_tokens,
        counts.total_cost_usd,
        counts.audit_events,
    );
    Ok((
        [(
            axum::http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4",
        )],
        body,
    ))
}
