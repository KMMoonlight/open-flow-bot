use std::path::PathBuf;

use axum::Json;
use axum::extract::{Path, State};

use crate::auth::Admin;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::backup;
use crate::state::AppState;

/// List the scheduled/manual backups kept on disk.
/// 备份总览。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct BackupOverview {
    pub root: String,
    pub enabled: bool,
    pub interval_hours: u64,
    pub keep: usize,
    pub backups: Vec<backup::BackupEntry>,
}

/// 校验一个备份的结果。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct BackupVerify {
    pub name: String,
    /// `ok` / `skipped` / `missing` / 具体问题。
    pub integrity: String,
    /// 跳过或缺失时的说明。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

pub async fn list(State(state): State<AppState>, _admin: Admin) -> ApiResult<Json<BackupOverview>> {
    let root = backup::root_dir(&state.config);
    Ok(Json(BackupOverview {
        root: root.display().to_string(),
        enabled: state.config.backup_enabled,
        interval_hours: state.config.backup_interval_hours,
        keep: state.config.backup_keep,
        backups: backup::list(&root),
    }))
}

/// Run a backup right now instead of waiting for the next scheduled slot.
pub async fn create(
    State(state): State<AppState>,
    admin: Admin,
) -> ApiResult<Json<backup::BackupCreated>> {
    let root = backup::root_dir(&state.config);
    let summary = backup::create(&root, &state.db, &state.config)
        .await
        .map_err(ApiError::internal)?;
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "backup.created",
        None,
        serde_json::json!({"path": summary.path.display().to_string(), "bytes": summary.bytes}),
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
) -> ApiResult<Json<BackupVerify>> {
    let root = backup::root_dir(&state.config);
    let target = backup::resolve(&root, &name);
    if !target.exists() {
        return Err(ApiError::NotFound("backup not found".into()));
    }
    if !target.is_dir() {
        return Ok(Json(BackupVerify {
            name,
            integrity: "skipped".into(),
            detail: Some(
                "only directory backups can be verified; restore the archive to check it".into(),
            ),
        }));
    }
    let db_path: PathBuf = target.join("agent.db");
    if !db_path.exists() {
        return Ok(Json(BackupVerify {
            name,
            integrity: "missing".into(),
            detail: Some("backup has no agent.db".into()),
        }));
    }
    let integrity = backup::verify_dir(&db_path).await;
    Ok(Json(BackupVerify {
        name,
        integrity,
        detail: None,
    }))
}
