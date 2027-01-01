use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

use crate::agent::executor_client::ExecutorClient;
use crate::config::Config;
use crate::services::backup::{safe_scope, snapshots_dir};

pub use crate::db::bots::{
    BotChanges, archive_bot, bot_for_user, create_bot, default_bot, ensure_default_bot, get_bot,
    list_bots, unarchive_bot, update_bot,
};
pub use crate::db::users::{
    active_admin_count, create_user, create_user_with_password, enable_user, get_user, list_users,
    set_role,
};

#[derive(Clone, Debug, FromRow, Serialize, ts_rs::TS)]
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

#[derive(Clone, Debug, Serialize, ts_rs::TS)]
pub struct PurgeSummary {
    pub user_id: String,
    pub name: String,
    pub bots: usize,
    pub snapshots_purged: bool,
}

pub async fn purge_user(
    db: &SqlitePool,
    config: &Config,
    user_id: &str,
) -> anyhow::Result<PurgeSummary> {
    let user = get_user(db, user_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("user not found"))?;
    let bot_ids = crate::db::bots::ids_for_user(db, user_id).await?;
    let mut tx = db.begin().await?;
    let statements = [
        "DELETE FROM message_attachments WHERE message_seq IN (SELECT seq FROM messages WHERE conversation_id IN (SELECT id FROM conversations WHERE user_id = ?))",
        "DELETE FROM message_embeddings WHERE user_id = ?",
        "DELETE FROM approvals WHERE turn_id IN (SELECT id FROM turns WHERE user_id = ?)",
        "DELETE FROM turns WHERE user_id = ?",
        "DELETE FROM messages WHERE conversation_id IN (SELECT id FROM conversations WHERE user_id = ?)",
        "DELETE FROM conversation_summaries WHERE conversation_id IN (SELECT id FROM conversations WHERE user_id = ?)",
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
    if config.sandbox.is_some() {
        sync_execution(db, &ExecutorClient::new(config), user_id).await;
    } else {
        sqlx::query("DELETE FROM execution_sync WHERE user_id=?")
            .bind(user_id)
            .execute(db)
            .await?;
    }

    if config.sandbox.is_some() {
        let _ = std::fs::remove_dir_all(config.files_dir_for_user(user_id));
        let _ = std::fs::remove_dir_all(config.workspace_dir_for_user(user_id));
        let _ = std::fs::remove_dir_all(config.skills_dir_for_user(user_id));
        for bot_id in &bot_ids {
            let _ =
                std::fs::remove_dir_all(config.data_dir.join("memory").join(safe_scope(bot_id)));
        }
    }
    let snapshots_purged = config.sandbox.is_none()
        || match ExecutorClient::new(config).snapshot_purge(user_id).await {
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

pub async fn sync_execution(db: &SqlitePool, executor: &ExecutorClient, user: &str) -> Option<u64> {
    static ORDER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _ordered = ORDER.lock().await;
    for _ in 0..3 {
        let Some((suspend, revision)) = crate::db::account_limits::pending_for(db, user)
            .await
            .ok()?
        else {
            return Some(0);
        };
        let action = if suspend { "suspend" } else { "resume" };
        let result = executor.resources(user, action).await.ok()?;
        let active = result["active"].as_u64()?;
        if result["suspended"].as_bool() != Some(suspend) || (suspend && active > 0) {
            return None;
        }
        let count = result["signalled"].as_u64()?;
        if crate::db::account_limits::done(db, user, &revision)
            .await
            .ok()?
        {
            let _ = super::audit::record(
                db,
                None,
                "user.execution_synced",
                Some(user),
                serde_json::json!({"suspended":suspend,"signalled":count,"active":active}),
            )
            .await;
            return Some(count);
        }
    }
    None
}
pub async fn retry_execution_sync(db: SqlitePool, executor: ExecutorClient) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(15));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let Ok(users) = crate::db::account_limits::pending(&db).await else {
            continue;
        };
        for user in users {
            if sync_execution(&db, &executor, &user).await.is_none() {
                break;
            }
        }
    }
}
