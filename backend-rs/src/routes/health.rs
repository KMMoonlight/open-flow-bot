use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::state::AppState;

pub async fn health(State(state): State<AppState>) -> Json<Value> {
    let database = crate::db::metrics::ping(&state.db).await;
    let details = if state.config.gateway_only {
        None
    } else {
        state.executor.health_details().await
    };
    let executor = state.config.gateway_only || details.is_some();
    let browser = details
        .as_ref()
        .and_then(|value| value.get("browser").cloned())
        .unwrap_or(Value::Null);
    let browser_ok = !matches!(browser, Value::Bool(false));
    Json(json!({
        "status": if database && executor && browser_ok { "ok" } else { "degraded" },
        "version": state.version,
        "database": database,
        "executor": (!state.config.gateway_only).then_some(executor),
            "gateway_only":state.config.gateway_only,
        "browser": browser,
    }))
}

pub async fn ready(State(state): State<AppState>) -> (axum::http::StatusCode, Json<Value>) {
    let database = crate::db::metrics::ping(&state.db).await;
    let details = if state.config.gateway_only {
        None
    } else {
        state.executor.health_details().await
    };
    let executor = state.config.gateway_only || details.is_some();
    let browser = details
        .as_ref()
        .and_then(|value| value.get("browser").cloned())
        .unwrap_or(Value::Null);
    let browser_ok = !matches!(browser, Value::Bool(false));
    let ready = database && executor && browser_ok;
    (
        if ready {
            axum::http::StatusCode::OK
        } else {
            axum::http::StatusCode::SERVICE_UNAVAILABLE
        },
        Json(json!({
            "status": if ready { "ready" } else { "not_ready" },
            "version": state.version,
            "database": database,
            "executor": (!state.config.gateway_only).then_some(executor),
            "gateway_only":state.config.gateway_only,
            "browser": browser,
        })),
    )
}
