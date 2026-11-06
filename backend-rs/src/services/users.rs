use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

use crate::agent::executor_client::ExecutorClient;
use crate::config::Config;
use crate::db::now_iso;
use crate::services::backup::{safe_scope, snapshots_dir};

#[derive(Clone, Debug, FromRow, Serialize)]
pub struct UserRow {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub role: String,
    pub has_password: bool,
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
    sqlx::query_as(&format!(
        "SELECT {}, password_hash IS NOT NULL AS has_password FROM users WHERE id = ?",
        crate::db::models::USER_COLUMNS
    ))
    .bind(id)
    .fetch_optional(db)
    .await
}

pub async fn list_users(db: &SqlitePool) -> Result<Vec<UserRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {}, password_hash IS NOT NULL AS has_password FROM users ORDER BY created_at ASC",
        crate::db::models::USER_COLUMNS
    ))
    .fetch_all(db)
    .await
}

pub async fn create_user(
    db: &SqlitePool,
    name: &str,
    email: Option<&str>,
) -> Result<UserRow, sqlx::Error> {
    create_user_with_password(db, name, email, None).await
}

pub async fn create_user_with_password(
    db: &SqlitePool,
    name: &str,
    email: Option<&str>,
    password_hash: Option<&str>,
) -> Result<UserRow, sqlx::Error> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO users(id, name, email, role, created_at, password_hash, password_updated_at)
         SELECT ?, ?, ?, CASE WHEN EXISTS(SELECT 1 FROM users WHERE disabled_at IS NULL) THEN 'user' ELSE 'admin' END, ?, ?, ?
         WHERE NOT EXISTS(SELECT 1 FROM users WHERE lower(name) = lower(?))",
    )
    .bind(&id)
    .bind(name.trim())
    .bind(email.map(str::trim).filter(|value| !value.is_empty()))
    .bind(&created)
    .bind(password_hash)
    .bind(password_hash.map(|_| &created))
    .bind(name.trim())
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

pub async fn enable_user(db: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    let result =
        sqlx::query("UPDATE users SET disabled_at = NULL WHERE id = ? AND disabled_at IS NOT NULL")
            .bind(id)
            .execute(db)
            .await?;
    Ok(result.rows_affected() == 1)
}

/// Number of enabled admins, optionally ignoring one user.
///
/// Used before demoting, disabling or deleting an admin: the last one must
/// stay, otherwise nobody could reach the console again.
pub async fn active_admin_count(
    db: &SqlitePool,
    exclude: Option<&str>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM users WHERE role = 'admin' AND disabled_at IS NULL AND id != COALESCE(?, '')",
    )
    .bind(exclude)
    .fetch_one(db)
    .await
}

/// Revoke every device token of a user (disabling is meant to cut access now).
pub async fn revoke_devices(db: &SqlitePool, user_id: &str) -> Result<u64, sqlx::Error> {
    let result =
        sqlx::query("UPDATE devices SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL")
            .bind(now_iso())
            .bind(user_id)
            .execute(db)
            .await?;
    Ok(result.rows_affected())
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
    sqlx::query_as(&format!(
        "SELECT {} FROM bots WHERE id = ?",
        crate::db::models::BOT_COLUMNS
    ))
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
        sqlx::query_as(&format!(
            "SELECT {} FROM bots WHERE user_id = ? ORDER BY created_at ASC",
            crate::db::models::BOT_COLUMNS
        ))
        .bind(user_id)
        .fetch_all(db)
        .await
    } else {
        sqlx::query_as(&format!(
            "SELECT {} FROM bots WHERE user_id = ? AND archived_at IS NULL ORDER BY created_at ASC",
            crate::db::models::BOT_COLUMNS
        ))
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
    sqlx::query_as(&format!(
        "SELECT {} FROM bots WHERE id = ? AND user_id = ? AND archived_at IS NULL",
        crate::db::models::BOT_COLUMNS
    ))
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

/// Everything removed when a user is deleted, for the audit trail and the CLI.
#[derive(Clone, Debug, Serialize, ts_rs::TS)]
pub struct PurgeSummary {
    pub user_id: String,
    pub name: String,
    pub bots: usize,
    pub snapshots_purged: bool,
}

/// Delete a user and every row that belongs to them.
///
/// Destructive and irreversible: callers must have already asked for explicit
/// confirmation (`ADMIN_DELETE_CONFIRM=1` on the CLI, `?confirm=delete` over
/// HTTP). The transaction deletes children before parents so foreign keys hold.
pub async fn purge_user(
    db: &SqlitePool,
    config: &Config,
    user_id: &str,
) -> anyhow::Result<PurgeSummary> {
    let user = get_user(db, user_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("user not found"))?;
    let bot_ids: Vec<(String,)> = sqlx::query_as("SELECT id FROM bots WHERE user_id = ?")
        .bind(user_id)
        .fetch_all(db)
        .await?;
    let mut tx = db.begin().await?;
    let statements = [
        "DELETE FROM message_attachments WHERE message_seq IN (SELECT seq FROM messages WHERE conversation_id IN (SELECT id FROM conversations WHERE user_id = ?))",
        "DELETE FROM message_embeddings WHERE user_id = ?",
        "DELETE FROM approvals WHERE turn_id IN (SELECT id FROM turns WHERE user_id = ?)",
        "DELETE FROM turns WHERE user_id = ?",
        "DELETE FROM messages WHERE conversation_id IN (SELECT id FROM conversations WHERE user_id = ?)",
        "DELETE FROM conversation_summaries WHERE conversation_id IN (SELECT id FROM conversations WHERE user_id = ?)",
        "DELETE FROM conversation_heartbeats WHERE user_id = ?",
        "DELETE FROM conversations WHERE user_id = ?",
        "DELETE FROM job_runs WHERE job_id IN (SELECT id FROM jobs WHERE user_id = ?)",
        "DELETE FROM jobs WHERE user_id = ?",
        "DELETE FROM webhook_deliveries WHERE user_id = ?",
        "DELETE FROM webhook_nonces WHERE webhook_id IN (SELECT id FROM webhooks WHERE user_id = ?)",
        "DELETE FROM webhooks WHERE user_id = ?",
        "DELETE FROM subagent_runs WHERE user_id = ?",
        "DELETE FROM goals WHERE user_id = ?",
        "DELETE FROM notifications WHERE user_id = ?",
        "DELETE FROM events WHERE user_id = ?",
        "DELETE FROM memories WHERE user_id = ?",
        "DELETE FROM mcp_servers WHERE user_id = ?",
        "DELETE FROM secrets WHERE user_id = ?",
        "DELETE FROM files WHERE user_id = ?",
        "DELETE FROM user_settings WHERE user_id = ?",
        "DELETE FROM pairing_codes WHERE user_id = ?",
        "DELETE FROM devices WHERE user_id = ?",
        "DELETE FROM bots WHERE user_id = ?",
        "DELETE FROM audit_log WHERE user_id = ?",
        "DELETE FROM users WHERE id = ?",
    ];
    for statement in statements {
        sqlx::query(statement)
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;

    let _ = std::fs::remove_dir_all(config.files_dir_for_user(user_id));
    let _ = std::fs::remove_dir_all(config.workspace_dir_for_user(user_id));
    let _ = std::fs::remove_dir_all(config.skills_dir_for_user(user_id));
    for (bot_id,) in &bot_ids {
        let _ = std::fs::remove_dir_all(config.data_dir.join("memory").join(safe_scope(bot_id)));
    }
    // Snapshots normally live next to the executor (a container path that the
    // backend cannot reach); ask it to purge, and only fall back to the local
    // directory when it declines.
    let snapshots_purged = match ExecutorClient::new(config).snapshot_purge(user_id).await {
        Ok(value) => value
            .get("removed")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        Err(error) => {
            eprintln!("warning: executor snapshot purge failed: {error}");
            false
        }
    };
    if !snapshots_purged {
        let _ = std::fs::remove_dir_all(snapshots_dir().join(safe_scope(user_id)));
    }
    Ok(PurgeSummary {
        user_id: user.id,
        name: user.name,
        bots: bot_ids.len(),
        snapshots_purged,
    })
}
