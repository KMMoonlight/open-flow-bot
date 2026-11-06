use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::ApiResult;
use crate::state::AppState;

pub async fn metrics(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let counts = crate::db::metrics::user_counts(&state.db, &device.user_id).await?;
    Ok(Json(json!({
        "server_time": now_iso(),
        "version": state.version,
        "uptime_seconds": state.started_at.elapsed().as_secs(),
        "devices_active": counts.devices_active,
        "conversations": counts.conversations,
        "messages": counts.messages,
        "turns": counts.turns,
        "approvals_pending": counts.approvals_pending,
        "jobs_enabled": counts.jobs_enabled,
        "subagent_runs": counts.subagent_runs,
        "mcp_servers": counts.mcp_servers,
        "total_tokens": counts.total_tokens,
        "total_cost_usd": counts.total_cost_usd,
        "audit_events": counts.audit_events,
    })))
}

pub async fn heartbeat(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    let database = crate::db::metrics::ping(&state.db).await;
    Ok(Json(json!({
        "status": if database { "ok" } else { "degraded" },
        "time": now_iso(),
        "version": state.version,
        "database": database,
    })))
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
