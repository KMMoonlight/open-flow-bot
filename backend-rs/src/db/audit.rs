use sqlx::SqlitePool;

use super::models::AuditRow;

pub async fn list(
    pool: &SqlitePool,
    user_id: &str,
    action: Option<&str>,
    since_id: Option<i64>,
    limit: i64,
) -> Result<Vec<AuditRow>, sqlx::Error> {
    const BASE: &str = "SELECT id, device_id, action, target, detail_json, created_at \
         FROM audit_log WHERE user_id = ?";
    const TAIL: &str = " ORDER BY id DESC LIMIT ?";
    match (action, since_id) {
        (Some(action), Some(since_id)) => {
            sqlx::query_as(&format!("{BASE} AND action = ? AND id > ?{TAIL}"))
                .bind(user_id)
                .bind(action)
                .bind(since_id)
                .bind(limit)
                .fetch_all(pool)
                .await
        }
        (Some(action), None) => {
            sqlx::query_as(&format!("{BASE} AND action = ?{TAIL}"))
                .bind(user_id)
                .bind(action)
                .bind(limit)
                .fetch_all(pool)
                .await
        }
        (None, Some(since_id)) => {
            sqlx::query_as(&format!("{BASE} AND id > ?{TAIL}"))
                .bind(user_id)
                .bind(since_id)
                .bind(limit)
                .fetch_all(pool)
                .await
        }
        (None, None) => {
            sqlx::query_as(&format!("{BASE}{TAIL}"))
                .bind(user_id)
                .bind(limit)
                .fetch_all(pool)
                .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    async fn seed(pool: &SqlitePool, user_id: &str, action: &str) {
        sqlx::query(
            "INSERT INTO audit_log(user_id, action, target, detail_json, created_at) VALUES(?, ?, NULL, '{}', '2024-01-01T00:00:00Z')",
        )
        .bind(user_id)
        .bind(action)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn filters_are_combinable_and_scoped() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();
        seed(&pool, "u-1", "a.one").await;
        seed(&pool, "u-1", "a.two").await;
        seed(&pool, "u-2", "a.one").await;

        assert_eq!(list(&pool, "u-1", None, None, 50).await.unwrap().len(), 2);
        assert_eq!(
            list(&pool, "u-1", Some("a.one"), None, 50)
                .await
                .unwrap()
                .len(),
            1
        );
        let first = list(&pool, "u-1", None, Some(0), 1).await.unwrap()[0]
            .id
            .to_string();
        let since: i64 = first.parse().unwrap();
        assert!(
            list(&pool, "u-1", None, Some(since), 50)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(list(&pool, "u-2", None, None, 50).await.unwrap().len(), 1);
    }
}
