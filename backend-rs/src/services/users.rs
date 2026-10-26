use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

use crate::db::now_iso;

#[derive(Clone, Debug, FromRow, Serialize)]
pub struct UserRow {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub role: String,
    pub created_at: String,
    pub disabled_at: Option<String>,
}

#[derive(Clone, Debug, FromRow, Serialize)]
pub struct BotRow {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub description: String,
    pub avatar: Option<String>,
    pub system_prompt: String,
    pub model: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
    pub settings_json: String,
}

pub async fn get_user(db: &SqlitePool, id: &str) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as("SELECT * FROM users WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn list_users(db: &SqlitePool) -> Result<Vec<UserRow>, sqlx::Error> {
    sqlx::query_as("SELECT * FROM users ORDER BY created_at ASC")
        .fetch_all(db)
        .await
}

pub async fn create_user(
    db: &SqlitePool,
    name: &str,
    email: Option<&str>,
) -> Result<UserRow, sqlx::Error> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO users(id, name, email, role, created_at)
         SELECT ?, ?, ?, CASE WHEN EXISTS(SELECT 1 FROM users WHERE disabled_at IS NULL) THEN 'user' ELSE 'admin' END, ?",
    )
    .bind(&id)
    .bind(name.trim())
    .bind(email.map(str::trim).filter(|value| !value.is_empty()))
    .bind(&created)
    .execute(db)
    .await?;
    get_user(db, &id).await?.ok_or(sqlx::Error::RowNotFound)
}

pub async fn disable_user(db: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    let result =
        sqlx::query("UPDATE users SET disabled_at = ? WHERE id = ? AND disabled_at IS NULL")
            .bind(now_iso())
            .bind(id)
            .execute(db)
            .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn set_role(db: &SqlitePool, id: &str, role: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE users SET role = ? WHERE id = ?")
        .bind(role)
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn get_bot(db: &SqlitePool, id: &str) -> Result<Option<BotRow>, sqlx::Error> {
    sqlx::query_as("SELECT * FROM bots WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn list_bots(
    db: &SqlitePool,
    user_id: &str,
    include_archived: bool,
) -> Result<Vec<BotRow>, sqlx::Error> {
    if include_archived {
        sqlx::query_as("SELECT * FROM bots WHERE user_id = ? ORDER BY created_at ASC")
            .bind(user_id)
            .fetch_all(db)
            .await
    } else {
        sqlx::query_as(
            "SELECT * FROM bots WHERE user_id = ? AND archived_at IS NULL ORDER BY created_at ASC",
        )
        .bind(user_id)
        .fetch_all(db)
        .await
    }
}

pub async fn bot_for_user(
    db: &SqlitePool,
    bot_id: &str,
    user_id: &str,
) -> Result<Option<BotRow>, sqlx::Error> {
    sqlx::query_as("SELECT * FROM bots WHERE id = ? AND user_id = ? AND archived_at IS NULL")
        .bind(bot_id)
        .bind(user_id)
        .fetch_optional(db)
        .await
}

pub async fn default_bot(db: &SqlitePool, user_id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM bots WHERE user_id = ? AND archived_at IS NULL ORDER BY created_at ASC LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await
}

pub async fn ensure_default_bot(db: &SqlitePool, user_id: &str) -> Result<String, sqlx::Error> {
    if let Some(id) = default_bot(db, user_id).await? {
        return Ok(id);
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO bots(id, user_id, name, description, system_prompt, created_at, updated_at) VALUES(?, ?, 'Default', '', '', ?, ?)",
    )
    .bind(&id)
    .bind(user_id)
    .bind(&created)
    .bind(&created)
    .execute(db)
    .await?;
    Ok(id)
}

pub async fn create_bot(
    db: &SqlitePool,
    user_id: &str,
    name: &str,
    description: &str,
    avatar: Option<&str>,
    system_prompt: &str,
    model: Option<&str>,
) -> Result<BotRow, sqlx::Error> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO bots(id, user_id, name, description, avatar, system_prompt, model, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(user_id)
    .bind(name.trim())
    .bind(description.trim())
    .bind(avatar.map(str::trim).filter(|value| !value.is_empty()))
    .bind(system_prompt.trim())
    .bind(model.map(str::trim).filter(|value| !value.is_empty()))
    .bind(&created)
    .bind(&created)
    .execute(db)
    .await?;
    get_bot(db, &id).await?.ok_or(sqlx::Error::RowNotFound)
}

pub struct BotChanges<'a> {
    pub name: Option<&'a str>,
    pub description: Option<&'a str>,
    pub avatar: Option<Option<&'a str>>,
    pub system_prompt: Option<&'a str>,
    pub model: Option<Option<&'a str>>,
}

pub async fn update_bot(
    db: &SqlitePool,
    bot_id: &str,
    changes: BotChanges<'_>,
) -> Result<Option<BotRow>, sqlx::Error> {
    let Some(row) = get_bot(db, bot_id).await? else {
        return Ok(None);
    };
    let name = changes.name.unwrap_or(&row.name);
    let description = changes.description.unwrap_or(&row.description);
    let avatar = match changes.avatar {
        Some(value) => value,
        None => row.avatar.as_deref(),
    };
    let system_prompt = changes.system_prompt.unwrap_or(&row.system_prompt);
    let model = match changes.model {
        Some(value) => value,
        None => row.model.as_deref(),
    };
    sqlx::query(
        "UPDATE bots SET name = ?, description = ?, avatar = ?, system_prompt = ?, model = ?, updated_at = ? WHERE id = ?",
    )
    .bind(name.trim())
    .bind(description.trim())
    .bind(avatar.map(str::trim).filter(|value| !value.is_empty()))
    .bind(system_prompt.trim())
    .bind(model.map(str::trim).filter(|value| !value.is_empty()))
    .bind(now_iso())
    .bind(bot_id)
    .execute(db)
    .await?;
    get_bot(db, bot_id).await
}

pub async fn archive_bot(db: &SqlitePool, bot_id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE bots SET archived_at = ?, updated_at = ? WHERE id = ? AND archived_at IS NULL",
    )
    .bind(now_iso())
    .bind(now_iso())
    .bind(bot_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn unarchive_bot(db: &SqlitePool, bot_id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE bots SET archived_at = NULL, updated_at = ? WHERE id = ? AND archived_at IS NOT NULL",
    )
    .bind(now_iso())
    .bind(bot_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}
