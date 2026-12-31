use crate::{
    auth::Device,
    db::{
        self,
        recovery::{self as store, RecoveryReceipt},
    },
    error::{ApiError, ApiResult},
    executor::snapshots::recovery::{Download, Operation, Protected, RecoveryPlan},
    services::audit,
    state::AppState,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

#[derive(Serialize, TS)]
pub struct RecoveryHistory {
    pub items: Vec<RecoveryReceipt>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prepare {
    pub version: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirm {
    pub plan_id: String,
    pub confirm: bool,
}

fn conflict() -> ApiError {
    ApiError::Conflict("工作区或快照已更新，请刷新恢复预览".into())
}
fn check(state: &AppState, user: &str) -> ApiResult<()> {
    if !state.config.restore_for(user) {
        return Err(ApiError::Forbidden("已开放快照核对和文件下载".into()));
    }
    Ok(())
}
fn valid(target: &str) -> ApiResult<()> {
    if !matches!(target.len(), 40 | 64) || !target.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(ApiError::NotFound("请从快照列表选择版本".into()));
    }
    Ok(())
}

pub async fn preview(state: &AppState, user: &str, target: String) -> ApiResult<RecoveryPlan> {
    valid(&target)?;
    let mut plan: RecoveryPlan = state
        .executor
        .recovery(Operation::Preview {
            scope: user.into(),
            target,
        })
        .await
        .map_err(|_| conflict())?;
    let mut conn = state.db.acquire().await?;
    if !store::available(&mut conn, user).await? {
        plan.blocked = Some("busy".into());
    }
    plan.can_prepare = state.config.restore_for(user) && plan.blocked.is_none() && plan.can_prepare;
    Ok(plan)
}
pub async fn download(
    state: &AppState,
    user: &str,
    target: String,
    index: usize,
) -> ApiResult<(String, Vec<u8>)> {
    valid(&target)?;
    let data: Download = state
        .executor
        .recovery(Operation::Download {
            scope: user.into(),
            target,
            index,
        })
        .await
        .map_err(|_| conflict())?;
    let bytes = STANDARD.decode(data.content).map_err(|_| conflict())?;
    Ok((data.name, bytes))
}
async fn note(
    db: &mut sqlx::SqliteConnection,
    device: &Device,
    row: &RecoveryReceipt,
) -> Result<(), sqlx::Error> {
    audit::record_scoped(
        db,
        Some(&device.id),
        Some(&device.user_id),
        None,
        "snapshot.recovery",
        Some(&row.target_id),
        json!({"id":row.id,"backup":row.backup_id,"changes":row.changes,"status":row.status}),
    )
    .await
}
pub async fn prepare(
    state: &AppState,
    device: &Device,
    target: String,
    body: Prepare,
) -> ApiResult<RecoveryReceipt> {
    let user = &device.user_id;
    check(state, user)?;
    valid(&target)?;
    if body.version.len() != 64 {
        return Err(conflict());
    }
    {
        let mut conn = state.db.acquire().await?;
        if !store::available(&mut conn, user).await? {
            return Err(conflict());
        }
    }
    let p: Protected = state
        .executor
        .recovery(Operation::Protect {
            scope: user.clone(),
            target: target.clone(),
            version: body.version,
        })
        .await
        .map_err(|_| conflict())?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    if !store::available(&mut tx, user).await? {
        return Err(conflict());
    }
    let row = RecoveryReceipt {
        id: uuid::Uuid::new_v4().simple().to_string(),
        target_id: target,
        backup_id: p.backup,
        version: p.version,
        changes: p.changes as i64,
        status: "prepared".into(),
        created_at: db::now_iso(),
        expires_at: (chrono::Utc::now() + chrono::Duration::minutes(10))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        finished_at: None,
    };
    store::insert(&mut tx, user, &row).await?;
    note(&mut tx, device, &row).await?;
    tx.commit().await?;
    Ok(row)
}

pub async fn apply(
    state: AppState,
    device: Device,
    target: String,
    body: Confirm,
) -> ApiResult<RecoveryReceipt> {
    let user = &device.user_id;
    check(&state, user)?;
    valid(&target)?;
    if !body.confirm {
        return Err(ApiError::BadRequest("请确认恢复这份完整快照".into()));
    }
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let mut row = store::get(&mut tx, user, &target, &body.plan_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("请重新准备保护副本".into()))?;
    if row.status == "restored" {
        return Ok(row);
    }
    if !store::available(&mut tx, user).await? || !store::claim(&mut tx, user, &row.id).await? {
        return Err(conflict());
    }
    row.status = "applying".into();
    note(&mut tx, &device, &row).await?;
    tx.commit().await?;
    let result: Result<serde_json::Value, _> = state
        .executor
        .recovery(Operation::Apply {
            scope: user.clone(),
            target: target.clone(),
            version: row.version.clone(),
            backup: row.backup_id.clone(),
        })
        .await;
    row.status = match result {
        Ok(v)
            if v["restored"] == true
                && v["target"] == target
                && v["backup"] == row.backup_id
                && v["changes"] == row.changes =>
        {
            "restored"
        }
        Ok(_) => "failed",
        Err(e) if e.starts_with("executor returned 409") => "conflict",
        Err(_) => "interrupted",
    }
    .into();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    store::finish(&mut tx, user, &row.id, &row.status).await?;
    note(&mut tx, &device, &row).await?;
    let saved = store::get(&mut tx, user, &target, &body.plan_id)
        .await?
        .ok_or_else(conflict)?;
    tx.commit().await?;
    if saved.status == "conflict" {
        return Err(conflict());
    }
    Ok(saved)
}
