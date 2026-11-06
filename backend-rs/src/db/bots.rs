//! `bots` 表的写操作。
//!
//! 读路径（列表、详情）走 `services::users`——那里已经是既有入口，且带默认 bot
//! 创建等业务规则。这里只放"直接写一行配置"这种没有业务逻辑的语句，避免为了统一
//! 而把服务层逻辑搬到 db。

use sqlx::SqlitePool;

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
