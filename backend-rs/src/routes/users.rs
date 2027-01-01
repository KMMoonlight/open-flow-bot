use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;

use crate::auth::Admin;
use crate::db::account_limits::{self, UserQuota};
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::password;
use crate::services::users;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct CreateUser {
    pub name: String,
    pub email: Option<String>,
    pub password: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuotaInput {
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    concurrency: Option<i64>,
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    storage_bytes: Option<i64>,
}

#[derive(Deserialize)]
pub struct PatchUser {
    pub quota: Option<QuotaInput>,
    pub role: Option<String>,
    pub disabled: Option<bool>,
    pub password: Option<String>,
}

#[derive(Deserialize)]
pub struct DeleteQuery {
    pub confirm: Option<String>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct UserResponse {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub role: String,
    pub has_password: bool,
    pub created_at: String,
    pub disabled_at: Option<String>,
}

impl From<&users::UserRow> for UserResponse {
    fn from(row: &users::UserRow) -> Self {
        Self {
            id: row.id.clone(),
            name: row.name.clone(),
            email: row.email.clone(),
            role: row.role.clone(),
            has_password: row.has_password,
            created_at: row.created_at.clone(),
            disabled_at: row.disabled_at.clone(),
        }
    }
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct UserList {
    pub default_quota: UserQuota,
    pub users: Vec<crate::db::users::UserListEntry>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct UserCreated {
    pub user: UserResponse,
}

#[derive(Debug, Default, serde::Serialize, ts_rs::TS)]
pub struct UserChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota: Option<UserQuota>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revoked_devices: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password_reset: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelled_turns: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped_processes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub execution_pending: Option<bool>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct UserDeleted {
    pub deleted: users::PurgeSummary,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct UserUpdated {
    pub user: UserResponse,
    pub changes: UserChanges,
}

pub async fn list(State(state): State<AppState>, _admin: Admin) -> ApiResult<Json<UserList>> {
    let users = crate::db::users::list_with_usage(&state.db, state.config.gateway_only).await?;
    let default_quota = UserQuota {
        concurrency: Some(state.config.max_concurrent_turns_per_user as i64),
        storage_bytes: Some(state.config.user_storage_quota_bytes),
    };
    Ok(Json(UserList {
        users,
        default_quota,
    }))
}

pub async fn create(
    State(state): State<AppState>,
    admin: Admin,
    Json(body): Json<CreateUser>,
) -> ApiResult<Json<UserCreated>> {
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(ApiError::BadRequest("name must be 1-100 characters".into()));
    }
    let email = body
        .email
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    if let Some(email) = email {
        if email.len() > 200 || !email.contains('@') {
            return Err(ApiError::BadRequest("invalid email".into()));
        }
    }
    if crate::db::users::name_taken(&state.db, name).await? {
        return Err(ApiError::Conflict("username is already in use".into()));
    }
    let password_hash = body
        .password
        .as_deref()
        .map(|value| {
            password::validate(value).map_err(|error| ApiError::BadRequest(error.into()))?;
            Ok::<_, ApiError>(password::hash_password(value))
        })
        .transpose()?;
    let user = users::create_user_with_password(&state.db, name, email, password_hash.as_deref())
        .await
        .map_err(|error| match error {
            sqlx::Error::RowNotFound => ApiError::Conflict("username is already in use".into()),
            other => ApiError::from(other),
        })?;
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "user.created",
        Some(&user.id),
        serde_json::json!({"name": user.name, "email": user.email, "role": user.role}),
    )
    .await;
    Ok(Json(UserCreated {
        user: UserResponse::from(&user),
    }))
}

pub async fn update(
    State(state): State<AppState>,
    admin: Admin,
    Path(user_id): Path<String>,
    Json(body): Json<PatchUser>,
) -> ApiResult<Json<UserUpdated>> {
    if let Some(quota) = &body.quota {
        if body.role.is_some() || body.disabled.is_some() || body.password.is_some() {
            return Err(ApiError::BadRequest("请单独保存用户配额".into()));
        }
        if quota.concurrency.is_some_and(|n| !(1..=64).contains(&n)) {
            return Err(ApiError::BadRequest("并发上限为 1 到 64 的整数".into()));
        }
        if quota
            .storage_bytes
            .is_some_and(|n| !(0..=1_000_000_000_000_000).contains(&n))
        {
            return Err(ApiError::BadRequest(
                "文件配额为 0 到 1,000,000,000,000,000 的整数字节".into(),
            ));
        }
    }
    let password_hash = body
        .password
        .as_deref()
        .map(|value| {
            password::validate(value).map_err(|error| ApiError::BadRequest(error.into()))?;
            if user_id == admin.0.user_id {
                return Err(ApiError::BadRequest(
                    "use the account password endpoint to change your own password".into(),
                ));
            }
            Ok(password::hash_password(value))
        })
        .transpose()?;
    let Some(target) = users::get_user(&state.db, &user_id).await? else {
        return Err(ApiError::NotFound("user not found".into()));
    };
    let self_id = admin.0.user_id.as_str();
    let mut changes = UserChanges::default();
    if let Some(input) = body.quota {
        let quota = UserQuota {
            concurrency: input.concurrency,
            storage_bytes: input.storage_bytes,
        };
        account_limits::set_quota(&state.db, &user_id, quota).await?;
        changes.quota = Some(quota);
    }

    if let Some(role) = body.role.as_deref() {
        if role != "admin" && role != "user" {
            return Err(ApiError::BadRequest("role must be admin or user".into()));
        }
        if role == "user" && user_id == self_id {
            return Err(ApiError::BadRequest(
                "refusing to demote the calling admin".into(),
            ));
        }
        if role == "user" && users::active_admin_count(&state.db, Some(&user_id)).await? == 0 {
            return Err(ApiError::BadRequest(
                "refusing to demote the last active admin".into(),
            ));
        }
        users::set_role(&state.db, &user_id, role).await?;
        changes.role = Some(role.to_string());
    }

    if let Some(disabled) = body.disabled {
        if disabled {
            if user_id == self_id {
                return Err(ApiError::BadRequest(
                    "refusing to disable the calling admin".into(),
                ));
            }
            if target.role == "admin"
                && users::active_admin_count(&state.db, Some(&user_id)).await? == 0
            {
                return Err(ApiError::BadRequest(
                    "refusing to disable the last active admin".into(),
                ));
            }
            if let Some((revoked, cancelled)) =
                crate::db::account_limits::suspend(&state.db, &user_id).await?
            {
                changes.cancelled_turns = Some(cancelled);
                changes.disabled = Some(true);
                changes.revoked_devices = Some(revoked);
            }
        } else if users::enable_user(&state.db, &user_id).await? {
            changes.disabled = Some(false);
        }
        let stopped = if state.config.gateway_only {
            sqlx::query("DELETE FROM execution_sync WHERE user_id=?")
                .bind(&user_id)
                .execute(&state.db)
                .await?;
            Some(0)
        } else {
            users::sync_execution(&state.db, &state.executor, &user_id).await
        };
        changes.execution_pending = Some(stopped.is_none());
        changes.stopped_processes = stopped;
    }

    if let Some(hash) = password_hash {
        let mut transaction = state.db.begin().await?;
        let now = crate::db::now_iso();
        crate::db::devices::set_password_in(&mut transaction, &user_id, &hash, &now).await?;
        let revoked = crate::db::devices::revoke_all_in(&mut transaction, &user_id, &now).await?;
        transaction.commit().await?;
        changes.password_reset = Some(true);
        changes.revoked_devices = Some(revoked);
    }
    let user = users::get_user(&state.db, &user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".into()))?;
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "user.updated",
        Some(&user_id),
        serde_json::to_value(&changes).unwrap_or_default(),
    )
    .await;
    Ok(Json(UserUpdated {
        user: UserResponse::from(&user),
        changes,
    }))
}

pub async fn delete(
    State(state): State<AppState>,
    admin: Admin,
    Path(user_id): Path<String>,
    Query(query): Query<DeleteQuery>,
) -> ApiResult<Json<UserDeleted>> {
    if query.confirm.as_deref() != Some("delete") {
        return Err(ApiError::BadRequest(
            "pass ?confirm=delete to delete a user permanently".into(),
        ));
    }
    if user_id == admin.0.user_id {
        return Err(ApiError::BadRequest(
            "refusing to delete the calling admin".into(),
        ));
    }
    let Some(target) = users::get_user(&state.db, &user_id).await? else {
        return Err(ApiError::NotFound("user not found".into()));
    };
    if target.role == "admin" && users::active_admin_count(&state.db, Some(&user_id)).await? == 0 {
        return Err(ApiError::BadRequest(
            "refusing to delete the last active admin".into(),
        ));
    }
    let summary = users::purge_user(&state.db, &state.config, &user_id)
        .await
        .map_err(ApiError::internal)?;
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "user.deleted",
        Some(&user_id),
        serde_json::json!({"name": summary.name, "bots": summary.bots, "snapshots": summary.snapshots_purged}),
    )
    .await;
    Ok(Json(UserDeleted { deleted: summary }))
}

#[derive(Debug, serde::Serialize, serde::Deserialize, ts_rs::TS)]
pub struct ExecutionPolicy {
    pub simultaneous: u64,
    pub cpu_seconds: u64,
    pub memory_bytes: u64,
    pub storage_bytes: u64,
    pub wall_seconds: u64,
}
#[derive(Debug, serde::Serialize, serde::Deserialize, ts_rs::TS)]
pub struct ExecutionUsage {
    pub active: u64,
    pub bytes: u64,
    pub suspended: bool,
    pub sandbox: String,
    pub network: bool,
    pub limits: ExecutionPolicy,
}
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct UserResources {
    pub execution: Option<ExecutionUsage>,
    pub execution_pending: bool,
    pub files_bytes: i64,
    pub files_limit: i64,
    pub daily_micros: i64,
    pub reserved_and_spent_micros: i64,
    pub input_per_ktok: i64,
    pub output_per_ktok: i64,
}
pub async fn resources(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
    device: crate::auth::Device,
) -> ApiResult<Json<UserResources>> {
    if device.user_id != user_id
        && users::get_user(&state.db, &device.user_id)
            .await?
            .is_none_or(|r| r.role != "admin" || r.disabled_at.is_some())
    {
        return Err(ApiError::Forbidden("请查看当前账号的资源。".into()));
    }
    users::get_user(&state.db, &user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("请核对账号。".into()))?;
    let pending = crate::db::account_limits::pending_for(&state.db, &user_id)
        .await?
        .is_some();
    let execution = state
        .executor
        .resources(&user_id, "status")
        .await
        .ok()
        .and_then(|v| serde_json::from_value(v).ok());
    let policy = crate::services::model_budget::Policy::read().map_err(ApiError::internal)?;
    Ok(Json(UserResources {
        execution,
        execution_pending: pending && !state.config.gateway_only,
        files_bytes: crate::db::files::used_bytes(&state.db, &user_id).await?,
        files_limit: account_limits::storage_limit(
            &state.db,
            &user_id,
            state.config.user_storage_quota_bytes,
        )
        .await?,
        daily_micros: policy.daily,
        reserved_and_spent_micros: crate::db::account_limits::spent(&state.db, &user_id).await?,
        input_per_ktok: policy.input,
        output_per_ktok: policy.output,
    }))
}
