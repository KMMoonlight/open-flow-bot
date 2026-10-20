use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::ApiResult;
use crate::state::AppState;

pub async fn metrics(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let user_id = &device.user_id;
    let devices: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE revoked_at IS NULL AND user_id = ?")
            .bind(user_id)
            .fetch_one(&state.db)
            .await?;
    let conversations: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversations WHERE user_id = ?")
            .bind(user_id)
            .fetch_one(&state.db)
            .await?;
    let messages: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM messages WHERE conversation_id IN (SELECT id FROM conversations WHERE user_id = ?)",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await?;
    let turns: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM turns WHERE user_id = ?")
        .bind(user_id)
        .fetch_one(&state.db)
        .await?;
    let approvals_pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM approvals WHERE status = 'pending' AND turn_id IN (SELECT id FROM turns WHERE user_id = ?)",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await?;
    let jobs_enabled: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE enabled = 1 AND user_id = ?")
            .bind(user_id)
            .fetch_one(&state.db)
            .await?;
    let subagents: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM subagent_runs WHERE user_id = ?")
        .bind(user_id)
        .fetch_one(&state.db)
        .await?;
    let mcp_servers: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM mcp_servers WHERE enabled = 1 AND user_id = ?")
            .bind(user_id)
            .fetch_one(&state.db)
            .await?;
    let total_tokens: i64 =
        sqlx::query_scalar("SELECT COALESCE(SUM(total_tokens), 0) FROM turns WHERE user_id = ?")
            .bind(user_id)
            .fetch_one(&state.db)
            .await?;
    let total_cost_usd: f64 = sqlx::query_scalar(
        "SELECT CAST(COALESCE(SUM(cost_usd), 0) AS REAL) FROM turns WHERE user_id = ?",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await?;
    let audit_events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE user_id = ?")
        .bind(user_id)
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({
        "server_time": now_iso(),
        "version": state.version,
        "uptime_seconds": state.started_at.elapsed().as_secs(),
        "devices_active": devices,
        "conversations": conversations,
        "messages": messages,
        "turns": turns,
        "approvals_pending": approvals_pending,
        "jobs_enabled": jobs_enabled,
        "subagent_runs": subagents,
        "mcp_servers": mcp_servers,
        "total_tokens": total_tokens,
        "total_cost_usd": total_cost_usd,
        "audit_events": audit_events,
    })))
}

pub async fn heartbeat(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    let database = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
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
    let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE disabled_at IS NULL")
        .fetch_one(&state.db)
        .await?;
    let devices: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE revoked_at IS NULL")
        .fetch_one(&state.db)
        .await?;
    let conversations: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversations")
        .fetch_one(&state.db)
        .await?;
    let messages: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages")
        .fetch_one(&state.db)
        .await?;
    let turns: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM turns")
        .fetch_one(&state.db)
        .await?;
    let running_turns: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM turns WHERE status = 'running'")
            .fetch_one(&state.db)
            .await?;
    let approvals_pending: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM approvals WHERE status = 'pending'")
            .fetch_one(&state.db)
            .await?;
    let jobs_enabled: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE enabled = 1")
        .fetch_one(&state.db)
        .await?;
    let total_tokens: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(total_tokens), 0) FROM turns")
        .fetch_one(&state.db)
        .await?;
    let total_cost_usd: f64 =
        sqlx::query_scalar("SELECT CAST(COALESCE(SUM(cost_usd), 0) AS REAL) FROM turns")
            .fetch_one(&state.db)
            .await?;
    let audit_events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log")
        .fetch_one(&state.db)
        .await?;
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
        users,
        devices,
        conversations,
        messages,
        turns,
        running_turns,
        approvals_pending,
        jobs_enabled,
        total_tokens,
        total_cost_usd,
        audit_events,
    );
    Ok((
        [(
            axum::http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4",
        )],
        body,
    ))
}
