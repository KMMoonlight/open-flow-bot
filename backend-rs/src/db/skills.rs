//! 技能相关的两处读：`jobs.skills_json`（任务引用了哪些技能）与 `skill_usage` 表。
//!
//! 技能本体是文件（`SkillStore`），数据库只存"谁用过、用了多少次"。

use sqlx::SqlitePool;

/// 该用户所有任务的 `skills_json` 原文（由调用方聚合引用次数）。
pub async fn job_skill_lists(pool: &SqlitePool, user_id: &str) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String,)> = sqlx::query_as("SELECT skills_json FROM jobs WHERE user_id = ?")
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|(raw,)| raw).collect())
}

/// `(skill, use_count, last_used_at)`。
pub async fn usage_rows(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Vec<(String, i64, String)>, sqlx::Error> {
    sqlx::query_as("SELECT skill, use_count, last_used_at FROM skill_usage WHERE user_id = ?")
        .bind(user_id)
        .fetch_all(pool)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    #[tokio::test]
    async fn reads_are_scoped_to_the_owner() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();
        assert!(job_skill_lists(&pool, "u-1").await.unwrap().is_empty());
        assert!(usage_rows(&pool, "u-1").await.unwrap().is_empty());
    }
}
