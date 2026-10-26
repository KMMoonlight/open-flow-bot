use std::path::PathBuf;

use axum::Json;
use axum::extract::{Path, State};
use serde_json::{Value, json};

use crate::auth::Admin;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::backup;
use crate::state::AppState;

/// List the scheduled/manual backups kept on disk.
pub async fn list(State(state): State<AppState>, _admin: Admin) -> ApiResult<Json<Value>> {
    let root = backup::root_dir(&state.config);
    Ok(Json(json!({
        "root": root.display().to_string(),
        "enabled": state.config.backup_enabled,
        "interval_hours": state.config.backup_interval_hours,
        "keep": state.config.backup_keep,
        "backups": backup::list(&root),
    })))
}

/// Run a backup right now instead of waiting for the next scheduled slot.
pub async fn create(State(state): State<AppState>, admin: Admin) -> ApiResult<Json<Value>> {
    let root = backup::root_dir(&state.config);
    let summary = backup::create(&root, &state.db, &state.config)
        .await
        .map_err(ApiError::internal)?;
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "backup.created",
        None,
        json!({"path": summary.path.display().to_string(), "bytes": summary.bytes}),
    )
    .await;
    Ok(Json(summary.to_json()))
}

/// Check the database inside a directory-style backup.
///
/// Encrypted archives (`.zip`/`.wba`) cannot be verified without the key, so
/// they report `skipped` instead of a false "ok".
pub async fn verify(
    State(state): State<AppState>,
    _admin: Admin,
    Path(name): Path<String>,
) -> ApiResult<Json<Value>> {
    let root = backup::root_dir(&state.config);
    let target = backup::resolve(&root, &name);
    if !target.exists() {
        return Err(ApiError::NotFound("backup not found".into()));
    }
    if !target.is_dir() {
        return Ok(Json(json!({
            "name": name,
            "integrity": "skipped",
            "detail": "only directory backups can be verified; restore the archive to check it",
        })));
    }
    let db_path: PathBuf = target.join("agent.db");
    if !db_path.exists() {
        return Ok(Json(json!({
            "name": name,
            "integrity": "missing",
            "detail": "backup has no agent.db",
        })));
    }
    let integrity = backup::verify_dir(&db_path).await;
    Ok(Json(json!({"name": name, "integrity": integrity})))
}
