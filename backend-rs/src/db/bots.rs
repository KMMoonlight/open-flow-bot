//! `bots` 表的读写。
//!
//! 业务规则（比如"每个用户至少有一个 bot"）仍留在 `services::users`；这里只放语句本身。
//! `BotRow` 定义在 `services::users`（与 `UserRow` 同处），这里引用而不是搬动它——
//! 搬它要动几十个调用点，收益为零。

use sqlx::SqlitePool;

use crate::db::now_iso;
use crate::services::users::BotRow;

/// 覆盖 bot 的 `settings_json`（控制台的设置页）。
pub async fn set_settings_json(
    pool: &SqlitePool,
    bot_id: &str,
    user_id: &str,
    settings_json: &str,
    updated_at: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE bots SET settings_json = ?, updated_at = ? WHERE id = ? AND user_id = ?",
    )
    .bind(settings_json)
    .bind(updated_at)
    .bind(bot_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

// ---- bot 读写（原 `services::users`，按分层约定搬到此处）----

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

/// 某用户所有 bot 的 id（删除用户时逐个清理工作树用）。
pub async fn ids_for_user(pool: &SqlitePool, user_id: &str) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM bots WHERE user_id = ?")
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|(id,)| id).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    #[tokio::test]
    async fn settings_write_is_scoped_to_the_owner() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();
        for user in ["u-1", "u-2"] {
            sqlx::query(
                "INSERT INTO users(id, name, role, created_at) VALUES(?, ?, 'user', '2024-01-01T00:00:00Z')",
            )
            .bind(user)
            .bind(user)
            .execute(&pool)
            .await
            .ok();
        }
        sqlx::query(
            "INSERT INTO bots(id, user_id, name, created_at, updated_at) \
             VALUES('b-1', 'u-1', 'bot', '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();

        // 别人的 bot 改不动
        assert!(
            !set_settings_json(&pool, "b-1", "u-2", "{}", "2024-02-01T00:00:00Z")
                .await
                .unwrap()
        );
        assert!(
            set_settings_json(
                &pool,
                "b-1",
                "u-1",
                "{\"model\":\"x\"}",
                "2024-02-01T00:00:00Z"
            )
            .await
            .unwrap()
        );
        let stored: String = sqlx::query_scalar("SELECT settings_json FROM bots WHERE id = 'b-1'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(stored.contains("\"model\":\"x\""));
    }
}
