use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::state::AppState;

pub async fn health(State(state): State<AppState>) -> Json<Value> {
    let database = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
    let executor = state.executor.health().await;
    Json(json!({
        "status": if database && executor { "ok" } else { "degraded" },
        "version": state.version,
        "database": database,
        "executor": executor,
    }))
}
