use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{Duration, SecondsFormat, Utc};
use sha2::{Digest, Sha256};

use personal_agent_backend::agent::executor_client::ExecutorClient;
use personal_agent_backend::auth::Device;
use personal_agent_backend::config::Config;
use personal_agent_backend::db;
use personal_agent_backend::services::pairing::{
    create_pairing_code, create_pairing_code_for_user,
};
use personal_agent_backend::services::provider_oauth::{self, Preset, ProfileInput};
use personal_agent_backend::services::secrets::SecretStore;
use personal_agent_backend::services::users;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let args: Vec<String> = std::env::args().collect();
    let config = Config::from_env()?;
    config.ensure_dirs()?;
    let pool = db::connect(&config).await?;
    let secrets = SecretStore::new(
        pool.clone(),
        config.secrets_key.as_deref(),
        config.secrets_key_previous.as_deref(),
    );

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
                        "{}  {:8}  {:5}  {}  {}",
                        row.id,
                        state,
                        row.role,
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
            Some("role") => {
                let (Some(user_id), Some(role)) = (args.get(3), args.get(4)) else {
                    eprintln!("usage: admin user role <user_id> <admin|user>");
                    std::process::exit(2);
                };
                if role != "admin" && role != "user" {
                    eprintln!("role must be admin or user");
                    std::process::exit(2);
                }
                if users::set_role(&pool, user_id, role).await? {
                    println!("updated");
                } else {
                    println!("user not found");
                }
            }
            _ => {
                eprintln!("usage: admin user <create|list|disable|enable|delete|role>");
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
        Some("oauth") => {
            oauth(&pool, &secrets, &config, &args[2..]).await?;
        }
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
            eprintln!("usage: admin <pair|user|oauth|audit|backup|restore|devices|revoke>");
            eprintln!("       admin user role <user_id> <admin|user>");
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

async fn oauth(
    pool: &sqlx::SqlitePool,
    secrets: &SecretStore,
    config: &Config,
    args: &[String],
) -> anyhow::Result<()> {
    match args.first().map(String::as_str) {
        Some("list") => {
            let rows = provider_oauth::list_profiles(pool)
                .await
                .map_err(|error| anyhow::anyhow!(error))?;
            if rows.is_empty() {
                println!("No OAuth provider profiles configured.");
                return Ok(());
            }
            for row in rows {
                println!(
                    "{}  mode={}  api={}  model={}  enabled={}  refresh={}  expires={}",
                    row.provider,
                    row.api_mode,
                    row.base_url,
                    row.model.unwrap_or_default(),
                    row.enabled != 0,
                    row.refresh_secret.is_some(),
                    row.expires_at.unwrap_or_else(|| "unknown".into()),
                );
            }
        }
        Some("presets") => {
            for name in provider_oauth::preset_names() {
                let preset = provider_oauth::preset(name).expect("known preset");
                println!(
                    "{} -> {} ({})",
                    preset.name, preset.provider, preset.api_mode
                );
                println!("  authorize: {}", preset.authorize_url);
                println!("  token:     {}", preset.token_url);
                println!("  model:     {}", preset.model);
            }
        }
        Some("delete") => {
            let Some(provider) = args.get(1) else {
                anyhow::bail!("usage: admin oauth delete <provider>");
            };
            let removed = provider_oauth::delete_profile(pool, secrets, provider)
                .await
                .map_err(|error| anyhow::anyhow!(error))?;
            if removed {
                println!("deleted OAuth provider {provider}");
            } else {
                println!("OAuth provider {provider} was not configured");
            }
        }
        Some("refresh") => {
            require_vault(secrets)?;
            let Some(provider) = args.get(1) else {
                anyhow::bail!("usage: admin oauth refresh <provider>");
            };
            provider_oauth::refresh_profile(pool, secrets, provider)
                .await
                .map_err(|error| anyhow::anyhow!(error))?;
            println!("refreshed OAuth token for {provider}");
        }
        Some("set") => {
            require_vault(secrets)?;
            oauth_set(pool, secrets, config, args).await?;
        }
        Some("login") => {
            require_vault(secrets)?;
            oauth_login(pool, secrets, config, args).await?;
        }
        Some("import") => {
            require_vault(secrets)?;
            oauth_import(pool, secrets, config, args).await?;
        }
        _ => {
            eprintln!("usage: admin oauth <list|presets|set|login|import|delete|refresh>");
            std::process::exit(2);
        }
    }
    Ok(())
}

fn require_vault(secrets: &SecretStore) -> anyhow::Result<()> {
    if !secrets.enabled() {
        anyhow::bail!("SECRETS_KEY must be configured to store OAuth tokens");
    }
    Ok(())
}

fn preset_for(name: &str) -> anyhow::Result<Preset> {
    provider_oauth::preset(name).ok_or_else(|| {
        anyhow::anyhow!(
            "unknown preset '{name}'; use one of: {}",
            provider_oauth::preset_names().join(", ")
        )
    })
}

fn preset_input(preset: &Preset, model: Option<&str>) -> ProfileInput {
    let mut input = ProfileInput::new(preset.provider);
    input.api_mode = preset.api_mode.into();
    input.base_url = preset.base_url.into();
    input.model = Some(model.unwrap_or(preset.model).to_string());
    input.token_url = preset.token_url.into();
    input.client_id = preset.client_id.into();
    input.scope = Some(preset.scope.into());
    input.token_style = preset.token_style.into();
    input.extra_headers = preset
        .extra_headers
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    input.account_header = preset.account_header.map(str::to_string);
    input
}

async fn oauth_login(
    pool: &sqlx::SqlitePool,
    secrets: &SecretStore,
    config: &Config,
    args: &[String],
) -> anyhow::Result<()> {
    let Some(name) = args.get(1) else {
        anyhow::bail!(
            "usage: admin oauth login <{}> [--model NAME] [--no-open]",
            provider_oauth::preset_names().join("|")
        );
    };
    let preset = preset_for(name)?;
    let flags = parse_flags(&args[2..], &["model", "no-open"])?;
    let model = first_flag(&flags, "model");
    let (verifier, challenge) = pkce();
    let state = random_state();
    let mut url = reqwest::Url::parse(preset.authorize_url)
        .map_err(|error| anyhow::anyhow!("invalid authorize URL: {error}"))?;
    {
        let mut query = url.query_pairs_mut();
        if preset.name == "anthropic" {
            query.append_pair("code", "true");
        }
        query
            .append_pair("client_id", preset.client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", preset.redirect_uri)
            .append_pair("scope", preset.scope)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state);
        if preset.name == "openai-codex" {
            query
                .append_pair("id_token_add_organizations", "true")
                .append_pair("codex_cli_simplified_flow", "true")
                .append_pair("prompt", "login");
        }
    }
    println!("Open this URL and approve access:\n\n{url}\n");
    if !flags.contains_key("no-open") {
        open_browser(url.as_str());
    }
    print!("Paste the authorization code or the full callback URL: ");
    std::io::stdout().flush().ok();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let (code, returned_state) = parse_oauth_code(&line)?;
    if let Some(returned) = returned_state {
        if returned != state {
            anyhow::bail!("OAuth state does not match; login aborted");
        }
    }
    let token =
        provider_oauth::exchange_authorization_code(&preset, &code, &verifier, Some(&state))
            .await
            .map_err(|error| anyhow::anyhow!(error))?;
    let access = token
        .get("access_token")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("token response has no access_token"))?;
    let refresh = token
        .get("refresh_token")
        .and_then(serde_json::Value::as_str);
    let expires_at = token
        .get("expires_in")
        .and_then(serde_json::Value::as_i64)
        .map(expiry_after)
        .or_else(|| provider_oauth::expiry_from_token(access));
    let account_id = preset.account_header.and_then(|_| {
        provider_oauth::account_id_from_token(access).or_else(|| {
            token
                .get("id_token")
                .and_then(serde_json::Value::as_str)
                .and_then(provider_oauth::account_id_from_token)
        })
    });
    let mut input = preset_input(&preset, model);
    input.access_token = Some(access.to_string());
    input.refresh_token = Some(refresh.unwrap_or_default().to_string());
    input.expires_at = expires_at;
    input.account_id = account_id;
    let saved = provider_oauth::upsert_profile(pool, config, secrets, input)
        .await
        .map_err(|error| anyhow::anyhow!(error))?;
    println!(
        "saved OAuth provider '{}' (model '{}')",
        saved.provider,
        saved.model.unwrap_or_else(|| preset.model.into())
    );
    println!(
        "Select it with model_provider={} (or MODEL_PROVIDER={})",
        saved.provider, saved.provider
    );
    Ok(())
}

async fn oauth_import(
    pool: &sqlx::SqlitePool,
    secrets: &SecretStore,
    config: &Config,
    args: &[String],
) -> anyhow::Result<()> {
    let Some(name) = args.get(1) else {
        anyhow::bail!(
            "usage: admin oauth import <{}> [--file PATH] [--model NAME]",
            provider_oauth::preset_names().join("|")
        );
    };
    let preset = preset_for(name)?;
    let flags = parse_flags(&args[2..], &["file", "model"])?;
    let path = match first_flag(&flags, "file") {
        Some(path) => PathBuf::from(path),
        None => default_credentials_path(&preset)?,
    };
    let raw = std::fs::read_to_string(&path)
        .map_err(|error| anyhow::anyhow!("read {}: {error}", path.display()))?;
    let value: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|error| anyhow::anyhow!("parse {}: {error}", path.display()))?;
    let mut input = preset_input(&preset, first_flag(&flags, "model"));
    match preset.name {
        "anthropic" => {
            let oauth = value.get("claudeAiOauth").unwrap_or(&value);
            let access = oauth
                .get("accessToken")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("credentials file has no accessToken"))?;
            let refresh = oauth
                .get("refreshToken")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let expires_at = oauth
                .get("expiresAt")
                .and_then(timestamp_value)
                .or_else(|| provider_oauth::expiry_from_token(access));
            input.access_token = Some(access.to_string());
            input.refresh_token = Some(refresh.to_string());
            input.expires_at = expires_at;
        }
        "openai-codex" => {
            let tokens = value.get("tokens").unwrap_or(&value);
            let access = tokens
                .get("access_token")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("credentials file has no access_token"))?;
            let refresh = tokens
                .get("refresh_token")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let account_id = tokens
                .get("account_id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
                .or_else(|| provider_oauth::account_id_from_token(access));
            let expires_at = provider_oauth::expiry_from_token(access).or_else(|| {
                value
                    .get("last_refresh")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                    .map(|value| {
                        (value.with_timezone(&Utc) + Duration::hours(1))
                            .to_rfc3339_opts(SecondsFormat::Secs, true)
                    })
            });
            input.access_token = Some(access.to_string());
            input.refresh_token = Some(refresh.to_string());
            input.expires_at = expires_at;
            input.account_id = account_id;
        }
        _ => anyhow::bail!("import is not supported for this preset"),
    }
    let saved = provider_oauth::upsert_profile(pool, config, secrets, input)
        .await
        .map_err(|error| anyhow::anyhow!(error))?;
    println!(
        "imported OAuth provider '{}' from {} (model '{}')",
        saved.provider,
        path.display(),
        saved.model.unwrap_or_default()
    );
    println!("Select it with model_provider={}", saved.provider);
    Ok(())
}

async fn oauth_set(
    pool: &sqlx::SqlitePool,
    secrets: &SecretStore,
    config: &Config,
    args: &[String],
) -> anyhow::Result<()> {
    let Some(provider) = args.get(1) else {
        anyhow::bail!(
            "usage: admin oauth set <provider> --base-url URL --token-url URL --access-token TOKEN [options]"
        );
    };
    let flags = parse_flags(
        &args[2..],
        &[
            "api-mode",
            "base-url",
            "model",
            "token-url",
            "client-id",
            "scope",
            "token-style",
            "header",
            "account-header",
            "account-id",
            "access-token",
            "refresh-token",
            "expires-at",
            "expires-in",
            "enabled",
            "disabled",
        ],
    )?;
    let existing = provider_oauth::get_profile(pool, provider)
        .await
        .map_err(|error| anyhow::anyhow!(error))?;
    let mut input = ProfileInput::new(provider);
    input.api_mode = first_flag(&flags, "api-mode")
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|row| row.api_mode.clone()))
        .unwrap_or_else(|| "chat".into());
    input.base_url = first_flag(&flags, "base-url")
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|row| row.base_url.clone()))
        .ok_or_else(|| anyhow::anyhow!("--base-url is required"))?;
    input.token_url = first_flag(&flags, "token-url")
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|row| row.token_url.clone()))
        .ok_or_else(|| anyhow::anyhow!("--token-url is required"))?;
    input.model = first_flag(&flags, "model")
        .map(str::to_string)
        .or_else(|| existing.as_ref().and_then(|row| row.model.clone()));
    input.client_id = first_flag(&flags, "client-id")
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|row| row.client_id.clone()))
        .unwrap_or_default();
    input.scope = first_flag(&flags, "scope")
        .map(str::to_string)
        .or_else(|| existing.as_ref().and_then(|row| row.scope.clone()));
    input.token_style = first_flag(&flags, "token-style")
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|row| row.token_style.clone()))
        .unwrap_or_else(|| "form".into());
    if let Some(headers) = flags.get("header") {
        for header in headers {
            let (name, value) = header
                .split_once(':')
                .ok_or_else(|| anyhow::anyhow!("--header must be 'Name: value'"))?;
            input
                .extra_headers
                .push((name.trim().to_string(), value.trim().to_string()));
        }
    } else if let Some(row) = &existing {
        input.extra_headers = stored_headers(row)?;
    }
    input.account_header = first_flag(&flags, "account-header")
        .map(str::to_string)
        .or_else(|| existing.as_ref().and_then(|row| row.account_header.clone()));
    input.account_id = first_flag(&flags, "account-id")
        .map(str::to_string)
        .or_else(|| existing.as_ref().and_then(|row| row.account_id.clone()));
    input.access_token = first_flag(&flags, "access-token")
        .map(str::to_string)
        .or_else(|| std::env::var("WENCY_OAUTH_ACCESS_TOKEN").ok());
    input.refresh_token = first_flag(&flags, "refresh-token")
        .map(str::to_string)
        .or_else(|| std::env::var("WENCY_OAUTH_REFRESH_TOKEN").ok());
    input.expires_at = first_flag(&flags, "expires-at")
        .map(str::to_string)
        .or_else(|| {
            first_flag(&flags, "expires-in")
                .and_then(|value| value.parse::<i64>().ok())
                .map(expiry_after)
        });
    input.enabled = if flags.contains_key("disabled") {
        Some(false)
    } else {
        first_flag(&flags, "enabled").map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
    };
    let saved = provider_oauth::upsert_profile(pool, config, secrets, input)
        .await
        .map_err(|error| anyhow::anyhow!(error))?;
    println!(
        "saved OAuth provider '{}' (mode {}, model {})",
        saved.provider,
        saved.api_mode,
        saved.model.unwrap_or_default()
    );
    Ok(())
}

fn stored_headers(profile: &provider_oauth::OAuthProfile) -> anyhow::Result<Vec<(String, String)>> {
    let Some(raw) = profile.extra_headers_json.as_deref() else {
        return Ok(vec![]);
    };
    let value: serde_json::Value = serde_json::from_str(raw)
        .map_err(|error| anyhow::anyhow!("invalid extra headers: {error}"))?;
    let mut headers = vec![];
    for item in value.as_array().into_iter().flatten() {
        let name = item
            .get("name")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("invalid extra header entry"))?;
        let value = item
            .get("value")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("invalid extra header entry"))?;
        headers.push((name.to_string(), value.to_string()));
    }
    Ok(headers)
}

fn default_credentials_path(preset: &Preset) -> anyhow::Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("cannot determine home directory; pass --file"))?;
    match preset.name {
        "anthropic" => Ok(home.join(".claude").join(".credentials.json")),
        "openai-codex" => Ok(home.join(".codex").join("auth.json")),
        _ => anyhow::bail!("no default credentials path for this preset"),
    }
}

fn timestamp_value(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Number(number) => {
            let raw = number.as_i64()?;
            let millis = if raw > 10_000_000_000 {
                raw
            } else {
                raw * 1000
            };
            chrono::DateTime::<Utc>::from_timestamp_millis(millis)
                .map(|value| value.to_rfc3339_opts(SecondsFormat::Secs, true))
        }
        serde_json::Value::String(value) => Some(value.clone()),
        _ => None,
    }
}

fn parse_flags(args: &[String], allowed: &[&str]) -> anyhow::Result<HashMap<String, Vec<String>>> {
    let mut flags: HashMap<String, Vec<String>> = HashMap::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let key = arg
            .strip_prefix("--")
            .ok_or_else(|| anyhow::anyhow!("unexpected argument: {arg}"))?;
        if !allowed.contains(&key) {
            anyhow::bail!("unknown option --{key}");
        }
        if matches!(key, "disabled" | "no-open") {
            flags
                .entry(key.to_string())
                .or_default()
                .push("true".into());
            index += 1;
            continue;
        }
        let value = args
            .get(index + 1)
            .ok_or_else(|| anyhow::anyhow!("--{key} requires a value"))?;
        flags
            .entry(key.to_string())
            .or_default()
            .push(value.clone());
        index += 2;
    }
    Ok(flags)
}

fn first_flag<'a>(flags: &'a HashMap<String, Vec<String>>, key: &str) -> Option<&'a str> {
    flags
        .get(key)
        .and_then(|values| values.first())
        .map(String::as_str)
}

fn expiry_after(seconds: i64) -> String {
    (Utc::now() + Duration::seconds(seconds.clamp(60, 365 * 24 * 3600)))
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn pkce() -> (String, String) {
    use rand::RngCore as _;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn random_state() -> String {
    use rand::RngCore as _;
    let mut bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn parse_oauth_code(raw: &str) -> anyhow::Result<(String, Option<String>)> {
    let raw = raw.trim();
    if raw.is_empty() {
        anyhow::bail!("no authorization code provided");
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        let url = reqwest::Url::parse(raw)
            .map_err(|error| anyhow::anyhow!("invalid callback URL: {error}"))?;
        let mut code = None;
        let mut state = None;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "code" => code = Some(value.into_owned()),
                "state" => state = Some(value.into_owned()),
                "error" | "error_description" => {
                    anyhow::bail!("authorization failed: {value}")
                }
                _ => {}
            }
        }
        return code
            .map(|code| (code, state))
            .ok_or_else(|| anyhow::anyhow!("callback URL has no code"));
    }
    if let Some((code, state)) = raw.split_once('#') {
        return Ok((code.trim().to_string(), Some(state.trim().to_string())));
    }
    Ok((raw.to_string(), None))
}

fn open_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let command = "open";
    #[cfg(target_os = "windows")]
    let command = "explorer";
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let command = "xdg-open";
    let _ = std::process::Command::new(command).arg(url).spawn();
}
