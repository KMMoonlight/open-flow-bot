use crate::state::AppState;
use axum::{Json, extract::State, http::StatusCode};
use serde_json::{Value, json};

async fn status(state: &AppState, healthy: &str, unavailable: &str) -> (bool, Json<Value>) {
    let database = crate::db::metrics::ping(&state.db).await;
    (
        database,
        Json(json!({
            "status": if database { healthy } else { unavailable },
            "version": state.version,
            "database": database,
            "gateway_only": true,
            "executor": null,
            "browser": null,
        })),
    )
}

pub async fn health(State(state): State<AppState>) -> Json<Value> {
    status(&state, "ok", "degraded").await.1
}

pub async fn ready(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    let (ready, body) = status(&state, "ready", "not_ready").await;
    (
        if ready {
            StatusCode::OK
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        },
        body,
    )
}
