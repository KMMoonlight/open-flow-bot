use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;

use crate::auth::Admin;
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
pub struct PatchUser {
    pub role: Option<String>,
    pub disabled: Option<bool>,
    pub password: Option<String>,
}

#[derive(Deserialize)]
pub struct DeleteQuery {
    pub confirm: Option<String>,
}

/// 用户条目（管理端）。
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
    pub users: Vec<UserResponse>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct UserCreated {
    pub user: UserResponse,
}

/// 一次更新实际改了哪些东西。
///
/// 用结构体而不是 `json!`：键集合是已知的（role / disabled / revoked_devices /
/// password_reset），拼 JSON 只会让前端拿到一个 `unknown`。
#[derive(Debug, Default, serde::Serialize, ts_rs::TS)]
pub struct UserChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revoked_devices: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password_reset: Option<bool>,
}

/// 删除用户的结果：把清掉了什么原样回给调用方。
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
    let rows = users::list_users(&state.db).await?;
    Ok(Json(UserList {
        users: rows.iter().map(UserResponse::from).collect(),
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
            if users::disable_user(&state.db, &user_id).await? {
                // Disabling must cut access immediately, not at token expiry.
                let revoked = users::revoke_devices(&state.db, &user_id).await?;
                changes.disabled = Some(true);
                changes.revoked_devices = Some(revoked);
            }
        } else if users::enable_user(&state.db, &user_id).await? {
            changes.disabled = Some(false);
        }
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
