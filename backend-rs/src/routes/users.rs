use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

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

pub async fn list(State(state): State<AppState>, _admin: Admin) -> ApiResult<Json<Value>> {
    let rows = users::list_users(&state.db).await?;
    Ok(Json(json!({"users": rows})))
}

pub async fn create(
    State(state): State<AppState>,
    admin: Admin,
    Json(body): Json<CreateUser>,
) -> ApiResult<Json<Value>> {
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
    let existing: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE lower(name) = lower(?)")
            .bind(name)
            .fetch_one(&state.db)
            .await?;
    if existing != 0 {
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
        json!({"name": user.name, "email": user.email, "role": user.role}),
    )
    .await;
    Ok(Json(json!({"user": user})))
}

pub async fn update(
    State(state): State<AppState>,
    admin: Admin,
    Path(user_id): Path<String>,
    Json(body): Json<PatchUser>,
) -> ApiResult<Json<Value>> {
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
    let mut changes = json!({});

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
        changes["role"] = json!(role);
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
                changes["disabled"] = json!(true);
                changes["revoked_devices"] = json!(revoked);
            }
        } else if users::enable_user(&state.db, &user_id).await? {
            changes["disabled"] = json!(false);
        }
    }

    if let Some(hash) = password_hash {
        let mut transaction = state.db.begin().await?;
        sqlx::query("UPDATE users SET password_hash = ?, password_updated_at = ? WHERE id = ?")
            .bind(hash)
            .bind(crate::db::now_iso())
            .bind(&user_id)
            .execute(&mut *transaction)
            .await?;
        let revoked = sqlx::query(
            "UPDATE devices SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL",
        )
        .bind(crate::db::now_iso())
        .bind(&user_id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        changes["password_reset"] = json!(true);
        changes["revoked_devices"] = json!(revoked.rows_affected());
    }
    let user = users::get_user(&state.db, &user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".into()))?;
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "user.updated",
        Some(&user_id),
        changes.clone(),
    )
    .await;
    Ok(Json(json!({"user": user, "changes": changes})))
}

pub async fn delete(
    State(state): State<AppState>,
    admin: Admin,
    Path(user_id): Path<String>,
    Query(query): Query<DeleteQuery>,
) -> ApiResult<Json<Value>> {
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
        json!({"name": summary.name, "bots": summary.bots, "snapshots": summary.snapshots_purged}),
    )
    .await;
    Ok(Json(json!({"deleted": summary})))
}
