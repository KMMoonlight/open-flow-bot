use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::state::AppState;

pub async fn health(State(state): State<AppState>) -> Json<Value> {
    let database = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
    let details = state.executor.health_details().await;
    let executor = details.is_some();
    let browser = details
        .as_ref()
        .and_then(|value| value.get("browser").cloned())
        .unwrap_or(Value::Null);
    let browser_ok = !matches!(browser, Value::Bool(false));
    Json(json!({
        "status": if database && executor && browser_ok { "ok" } else { "degraded" },
        "version": state.version,
        "database": database,
        "executor": executor,
        "browser": browser,
    }))
}

pub async fn ready(State(state): State<AppState>) -> (axum::http::StatusCode, Json<Value>) {
    let database = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
    let details = state.executor.health_details().await;
    let executor = details.is_some();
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
            "executor": executor,
            "browser": browser,
        })),
    )
}
