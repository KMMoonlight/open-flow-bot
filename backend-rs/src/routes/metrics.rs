use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::ApiResult;
use crate::state::AppState;

pub async fn metrics(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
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
    let approvals_pending: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM approvals WHERE status = 'pending'")
            .fetch_one(&state.db)
            .await?;
    let jobs_enabled: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE enabled = 1")
        .fetch_one(&state.db)
        .await?;
    let subagents: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM subagent_runs")
        .fetch_one(&state.db)
        .await?;
    let mcp_servers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mcp_servers WHERE enabled = 1")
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
