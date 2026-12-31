use sqlx::SqlitePool;

pub async fn value(
    pool: &SqlitePool,
    user_id: &str,
    key: &str,
) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT value FROM user_settings WHERE user_id = ? AND key = ?")
            .bind(user_id)
            .bind(key)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(value,)| value))
}

pub async fn set<'e>(
    pool: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user_id: &str,
    key: &str,
    value: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO user_settings(user_id, key, value) VALUES(?, ?, ?) \
         ON CONFLICT(user_id, key) DO UPDATE SET value = excluded.value",
    )
    .bind(user_id)
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn global_value(pool: &SqlitePool, key: &str) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(String,)> = sqlx::query_as("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|(value,)| value))
}

pub async fn users_with_truthy(pool: &SqlitePool, key: &str) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT user_id FROM user_settings WHERE key = ? AND lower(trim(value)) IN ('1','true','yes','on')",
    )
    .bind(key)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(user_id,)| user_id).collect())
}

pub async fn all_global<'e>(
    pool: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
) -> Result<std::collections::HashMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM settings")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().collect())
}

pub async fn all_for_user<'e>(
    pool: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user_id: &str,
) -> Result<std::collections::HashMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT key, value FROM user_settings WHERE user_id = ?")
            .bind(user_id)
            .fetch_all(pool)
            .await?;
    Ok(rows.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    #[tokio::test]
    async fn smart_default_upgrades_only_the_legacy_default() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut config = Config::build(dir.path().to_owned()).unwrap();
        assert_eq!(config.approval_mode, "smart");
        config.approval_mode = "dangerous".into();
        let pool = db::connect(&config).await.unwrap();
        assert_eq!(
            global_value(&pool, "approval_mode")
                .await
                .unwrap()
                .as_deref(),
            Some("dangerous")
        );
        set(&pool, "default", "approval_mode", "dangerous")
            .await
            .unwrap();
        pool.close().await;
        config.approval_mode = "smart".into();
        let pool = db::connect(&config).await.unwrap();
        assert_eq!(
            global_value(&pool, "approval_mode")
                .await
                .unwrap()
                .as_deref(),
            Some("smart")
        );
        assert_eq!(
            value(&pool, "default", "approval_mode")
                .await
                .unwrap()
                .as_deref(),
            Some("dangerous")
        );
        pool.close().await;
        config.approval_mode = "strict".into();
        let pool = db::connect(&config).await.unwrap();
        assert_eq!(
            global_value(&pool, "approval_mode")
                .await
                .unwrap()
                .as_deref(),
            Some("strict")
        );
        pool.close().await;
        config.approval_mode = "smart".into();
        let pool = db::connect(&config).await.unwrap();
        assert_eq!(
            global_value(&pool, "approval_mode")
                .await
                .unwrap()
                .as_deref(),
            Some("strict")
        );
    }

    #[tokio::test]
    async fn values_are_scoped_and_upserted() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();

        assert!(value(&pool, "u-1", "k").await.unwrap().is_none());
        set(&pool, "u-1", "k", "[\"a\"]").await.unwrap();
        assert_eq!(
            value(&pool, "u-1", "k").await.unwrap().as_deref(),
            Some("[\"a\"]")
        );
        assert!(value(&pool, "u-2", "k").await.unwrap().is_none());
        set(&pool, "u-1", "k", "[\"b\"]").await.unwrap();
        assert_eq!(
            value(&pool, "u-1", "k").await.unwrap().as_deref(),
            Some("[\"b\"]")
        );
    }
}
