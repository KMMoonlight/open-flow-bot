use std::path::{Path, PathBuf};

use chrono::{Duration, Utc};

use personal_agent_backend::agent::executor_client::ExecutorClient;
use personal_agent_backend::auth::Device;
use personal_agent_backend::config::Config;
use personal_agent_backend::db;
use personal_agent_backend::services::pairing::{
    create_pairing_code, create_pairing_code_for_user,
};
use personal_agent_backend::services::users;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let args: Vec<String> = std::env::args().collect();
    let config = Config::from_env()?;
    config.ensure_dirs()?;
    let pool = db::connect(&config).await?;

    match args.get(1).map(String::as_str) {
        Some("pair") => {
            let mut user_id = "default";
            let mut index = 2;
            while index < args.len() {
                if args[index] == "--user" {
                    let Some(value) = args.get(index + 1) else {
                        eprintln!("usage: admin pair [--user <user_id>]");
                        std::process::exit(2);
                    };
                    user_id = value;
                    index += 2;
                } else {
                    eprintln!("usage: admin pair [--user <user_id>]");
                    std::process::exit(2);
                }
            }
            let code = if user_id == "default" {
                create_pairing_code(&pool, 10).await?
            } else {
                create_pairing_code_for_user(&pool, user_id, 10).await?
            };
            println!("Pairing code: {code}");
            println!("User: {user_id}");
            println!("Expires in: 10 minutes");
            if let Some(base) = &config.public_base_url {
                println!("Server: {base}");
            }
            println!();
            println!("Open the app, enter the server URL, then this code.");
        }
        Some("user") => match args.get(2).map(String::as_str) {
            Some("create") => {
                let Some(name) = args.get(3) else {
                    eprintln!("usage: admin user create <name> [email]");
                    std::process::exit(2);
                };
                let user = users::create_user(&pool, name, args.get(4).map(String::as_str)).await?;
                println!(
                    "{}  {}  {}",
                    user.id,
                    user.name,
                    user.email.unwrap_or_default()
                );
            }
            Some("list") => {
                let rows = users::list_users(&pool).await?;
                for row in rows {
                    let state = if row.disabled_at.is_some() {
                        "disabled"
                    } else {
                        "active"
                    };
                    println!(
                        "{}  {:8}  {}  {}",
                        row.id,
                        state,
                        row.name,
                        row.email.unwrap_or_default()
                    );
                }
            }
            Some("disable") => {
                let Some(user_id) = args.get(3) else {
                    eprintln!("usage: admin user disable <user_id>");
                    std::process::exit(2);
                };
                if users::disable_user(&pool, user_id).await? {
                    sqlx::query("UPDATE devices SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL")
                        .bind(db::now_iso())
                        .bind(user_id)
                        .execute(&pool)
                        .await?;
                    println!("disabled");
                } else {
                    println!("user not found or already disabled");
                }
            }
            Some("enable") => {
                let Some(user_id) = args.get(3) else {
                    eprintln!("usage: admin user enable <user_id>");
                    std::process::exit(2);
                };
                let result = sqlx::query(
                    "UPDATE users SET disabled_at = NULL WHERE id = ? AND disabled_at IS NOT NULL",
                )
                .bind(user_id)
                .execute(&pool)
                .await?;
                if result.rows_affected() == 1 {
                    println!("enabled");
                } else {
                    println!("user not found or already active");
                }
            }
            Some("export") => {
                let (Some(user_id), Some(target)) = (args.get(3), args.get(4)) else {
                    eprintln!("usage: admin user export <user_id> <target-dir>");
                    std::process::exit(2);
                };
                export_user(&pool, user_id, Path::new(target)).await?;
            }
            Some("delete") => {
                let Some(user_id) = args.get(3) else {
                    eprintln!("usage: admin user delete <user_id>");
                    std::process::exit(2);
                };
                if std::env::var("ADMIN_DELETE_CONFIRM").as_deref() != Ok("1") {
                    eprintln!("refusing to delete a user without ADMIN_DELETE_CONFIRM=1");
                    std::process::exit(2);
                }
                delete_user(&pool, &config, user_id).await?;
            }
            _ => {
                eprintln!("usage: admin user <create|list|disable|enable|export|delete>");
                std::process::exit(2);
            }
        },
        Some("backup") => {
            let Some(target) = args.get(2) else {
                eprintln!("usage: admin backup <target-dir>");
                std::process::exit(2);
            };
            backup(&pool, &config, Path::new(target)).await?;
        }
        Some("restore") => {
            let Some(source) = args.get(2) else {
                eprintln!("usage: admin restore <backup-dir>");
                std::process::exit(2);
            };
            if std::env::var("ADMIN_RESTORE_CONFIRM").as_deref() != Ok("1") {
                eprintln!("refusing to restore without ADMIN_RESTORE_CONFIRM=1; stop api first");
                std::process::exit(2);
            }
            restore(&pool, &config, Path::new(source)).await?;
        }
        Some("audit") => match args.get(2).map(String::as_str) {
            Some("prune") => {
                let Some(days) = args.get(3).and_then(|value| value.parse::<i64>().ok()) else {
                    eprintln!("usage: admin audit prune <days>");
                    std::process::exit(2);
                };
                if days < 1 {
                    eprintln!("days must be >= 1");
                    std::process::exit(2);
                }
                let cutoff = (Utc::now() - Duration::days(days))
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                let result = sqlx::query("DELETE FROM audit_log WHERE created_at < ?")
                    .bind(&cutoff)
                    .execute(&pool)
                    .await?;
                println!(
                    "pruned {} audit entries older than {}",
                    result.rows_affected(),
                    cutoff
                );
            }
            _ => {
                eprintln!("usage: admin audit prune <days>");
                std::process::exit(2);
            }
        },
        Some("devices") => {
            let rows: Vec<Device> =
                sqlx::query_as("SELECT * FROM devices ORDER BY created_at DESC")
                    .fetch_all(&pool)
                    .await?;
            if rows.is_empty() {
                println!("No devices paired. Run: admin pair");
            }
            for row in rows {
                let state = if row.revoked_at.is_some() {
                    "revoked"
                } else {
                    "active"
                };
                println!(
                    "{}  user={}  {:8}  {:8}  {}  last_seen={:?}",
                    row.id, row.user_id, state, row.platform, row.name, row.last_seen_at
                );
            }
        }
        Some("revoke") => {
            let Some(device_id) = args.get(2) else {
                eprintln!("usage: admin revoke <device_id>");
                std::process::exit(2);
            };
            let result = sqlx::query(
                "UPDATE devices SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL",
            )
            .bind(db::now_iso())
            .bind(device_id)
            .execute(&pool)
            .await?;
            if result.rows_affected() == 1 {
                println!("revoked");
            } else {
                println!("device not found or already revoked");
            }
        }
        _ => {
            eprintln!("usage: admin <pair|user|audit|backup|restore|devices|revoke>");
            std::process::exit(2);
        }
    }
    Ok(())
}

async fn export_user(pool: &sqlx::SqlitePool, user_id: &str, target: &Path) -> anyhow::Result<()> {
    let user = users::get_user(pool, user_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("user not found"))?;
    let settings: Vec<(String, String)> =
        sqlx::query_as("SELECT key, value FROM user_settings WHERE user_id = ? ORDER BY key")
            .bind(user_id)
            .fetch_all(pool)
            .await?;
    let bots: Vec<(String, String, String, Option<String>, String, Option<String>, Option<String>, String)> =
        sqlx::query_as(
            "SELECT id, name, description, avatar, system_prompt, model, archived_at, settings_json FROM bots WHERE user_id = ? ORDER BY created_at",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    let conversations: Vec<(String, String, String, String, String, Option<String>)> =
        sqlx::query_as(
            "SELECT id, bot_id, title, created_at, updated_at, archived_at FROM conversations WHERE user_id = ? ORDER BY created_at",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    let messages: Vec<(String, i64, String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT conversation_id, seq, role, content, tool_calls_json, created_at FROM messages WHERE conversation_id IN (SELECT id FROM conversations WHERE user_id = ?) ORDER BY conversation_id, seq",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let memories: Vec<(String, String, String, String, String)> = sqlx::query_as(
        "SELECT bot_id, content, source, created_at, updated_at FROM memories WHERE user_id = ? ORDER BY created_at",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let heartbeats: Vec<(String, String, i64, i64, String, Option<String>)> = sqlx::query_as(
        "SELECT conversation_id, prompt, interval_seconds, enabled, next_run_at, last_run_at FROM conversation_heartbeats WHERE user_id = ? ORDER BY created_at",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let goals: Vec<(String, String, String, String, String)> = sqlx::query_as(
        "SELECT bot_id, conversation_id, objective, status, created_at FROM goals WHERE user_id = ? ORDER BY created_at",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let jobs: Vec<(String, String, String, String, String, i64, Option<String>, Option<String>)> =
        sqlx::query_as(
            "SELECT name, schedule, kind, timezone, prompt, enabled, next_run_at, last_status FROM jobs WHERE user_id = ? ORDER BY created_at",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    let webhooks: Vec<(String, String, Option<String>, i64, i64, String)> = sqlx::query_as(
        "SELECT name, prompt_template, conversation_id, enabled, signature_required, created_at FROM webhooks WHERE user_id = ? ORDER BY created_at",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let mcp_servers: Vec<(String, String, Option<String>, Option<String>, i64)> = sqlx::query_as(
        "SELECT name, transport, command, url, enabled FROM mcp_servers WHERE user_id = ? ORDER BY created_at",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let secret_names: Vec<(String, String)> =
        sqlx::query_as("SELECT name, updated_at FROM secrets WHERE user_id = ? ORDER BY name")
            .bind(user_id)
            .fetch_all(pool)
            .await?;
    let devices: Vec<(String, String, String, String, Option<String>, Option<String>, Option<String>)> =
        sqlx::query_as(
            "SELECT id, name, platform, created_at, last_seen_at, revoked_at, push_provider FROM devices WHERE user_id = ? ORDER BY created_at",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    let audit: Vec<(i64, String, Option<String>, Option<String>, String)> = sqlx::query_as(
        "SELECT id, action, target, detail_json, created_at FROM audit_log WHERE user_id = ? ORDER BY id DESC LIMIT 1000",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    let payload = serde_json::json!({
        "exported_at": db::now_iso(),
        "user": {
            "id": user.id,
            "name": user.name,
            "email": user.email,
            "created_at": user.created_at,
            "disabled_at": user.disabled_at,
        },
        "settings": settings,
        "bots": bots.iter().map(|(id, name, description, avatar, system_prompt, model, archived_at, settings_json)| serde_json::json!({
            "id": id, "name": name, "description": description, "avatar": avatar,
            "system_prompt": system_prompt, "model": model, "archived_at": archived_at,
            "settings": serde_json::from_str::<serde_json::Value>(settings_json).unwrap_or(serde_json::Value::Null),
        })).collect::<Vec<_>>(),
        "conversations": conversations,
        "messages": messages,
        "memories": memories,
        "heartbeats": heartbeats,
        "goals": goals,
        "jobs": jobs,
        "webhooks": webhooks,
        "mcp_servers": mcp_servers,
        "secrets": secret_names,
        "devices": devices,
        "audit": audit,
    });
    std::fs::create_dir_all(target)?;
    let path = target.join(format!("user-{}.json", safe_scope(user_id)));
    std::fs::write(&path, serde_json::to_string_pretty(&payload)?)?;
    println!("export written to {}", path.display());
    Ok(())
}

async fn delete_user(
    pool: &sqlx::SqlitePool,
    config: &Config,
    user_id: &str,
) -> anyhow::Result<()> {
    let user = users::get_user(pool, user_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("user not found"))?;
    let bot_ids: Vec<(String,)> = sqlx::query_as("SELECT id FROM bots WHERE user_id = ?")
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    let mut tx = pool.begin().await?;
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
    let executor_purged = match ExecutorClient::new(config).snapshot_purge(user_id).await {
        Ok(value) => value
            .get("removed")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        Err(error) => {
            eprintln!("warning: executor snapshot purge failed: {error}");
            false
        }
    };
    if !executor_purged {
        let _ = std::fs::remove_dir_all(snapshots_dir().join(safe_scope(user_id)));
    }
    println!("deleted user {} ({})", user.id, user.name);
    Ok(())
}

fn safe_scope(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .filter(|value| value.is_ascii_alphanumeric() || *value == '_' || *value == '-')
        .collect();
    if cleaned.is_empty() {
        "default".into()
    } else {
        cleaned
    }
}

fn copy_dir(source: &Path, target: &Path) -> anyhow::Result<()> {
    if !source.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let target_path = target.join(entry.file_name());
        if source_path.is_dir() {
            copy_dir(&source_path, &target_path)?;
        } else if source_path.is_file() {
            std::fs::copy(&source_path, &target_path)?;
        }
    }
    Ok(())
}

async fn backup(pool: &sqlx::SqlitePool, config: &Config, target: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(target)?;
    let target_db = target.join("agent.db");
    if target_db.exists() {
        std::fs::remove_file(&target_db)?;
    }
    let escaped = target_db.to_string_lossy().replace('\'', "''");
    sqlx::query(&format!("VACUUM INTO '{}'", escaped))
        .execute(pool)
        .await?;
    for name in ["files", "workspace", "memory", "skills"] {
        copy_dir(&config.data_dir.join(name), &target.join(name))?;
    }
    let snapshots = snapshots_dir();
    if snapshots.exists() {
        copy_dir(&snapshots, &target.join("snapshots"))?;
    }
    println!("backup written to {}", target.display());
    Ok(())
}

async fn restore(_pool: &sqlx::SqlitePool, config: &Config, source: &Path) -> anyhow::Result<()> {
    let source_db = source.join("agent.db");
    if !source_db.exists() {
        anyhow::bail!("backup does not contain agent.db");
    }
    let db_path = config.data_dir.join("db").join("agent.db");
    std::fs::create_dir_all(db_path.parent().unwrap_or(&config.data_dir))?;
    std::fs::copy(&source_db, &db_path)?;
    let _ = std::fs::remove_file(config.data_dir.join("db").join("agent.db-wal"));
    let _ = std::fs::remove_file(config.data_dir.join("db").join("agent.db-shm"));
    for name in ["files", "workspace", "memory", "skills"] {
        copy_dir(&source.join(name), &config.data_dir.join(name))?;
    }
    let snapshots = snapshots_dir();
    if source.join("snapshots").exists() {
        copy_dir(&source.join("snapshots"), &snapshots)?;
    }
    println!("restore complete from {}", source.display());
    Ok(())
}

fn snapshots_dir() -> PathBuf {
    PathBuf::from(std::env::var("SNAPSHOTS_DIR").unwrap_or_else(|_| "/snapshots".into()))
}
