use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

use crate::agent::executor_client::ExecutorClient;
use crate::config::Config;
use crate::services::backup::{safe_scope, snapshots_dir};

// SQL 已搬进 `db::users`，这些 re-export 让 `services::users::get_user(...)` 等调用点
// 不必逐个改——路由层读起来仍是"服务层的用户操作"。
pub use crate::db::bots::{
    BotChanges, archive_bot, bot_for_user, create_bot, default_bot, ensure_default_bot, get_bot,
    list_bots, unarchive_bot, update_bot,
};
pub use crate::db::users::{
    active_admin_count, create_user, create_user_with_password, disable_user, enable_user,
    get_user, list_users, revoke_devices, set_role,
};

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

// 用户表的读写见 `crate::db::users`；这里保留 `UserRow` 供服务层与路由层共用。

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
