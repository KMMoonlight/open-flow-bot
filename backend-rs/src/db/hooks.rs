//! `lifecycle_hooks` 与 `hook_deliveries` 的读写。
//!
//! 钩子是**用户级配置**：列表、详情、更新、删除一律带 `user_id`；只有一个例外是
//! 运行期的 [`list_enabled`]——它按 `(user_id, bot_id)` 取该 bot 可用的钩子，bot 为
//! 空的钩子对所有 bot 生效，所以条件是 `bot_id IS NULL OR bot_id = ?`。
//!
//! 删除钩子必须同时清掉它的投递记录（没有外键级联），否则 `hook_deliveries` 会留下
//! 指向不存在钩子的行。

use sqlx::SqlitePool;

use super::models::{HookDeliveryRow, HookRow};

pub async fn count_for_user(pool: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM lifecycle_hooks WHERE user_id = ?")
        .bind(user_id)
        .fetch_one(pool)
        .await
}

pub async fn list_for_user(pool: &SqlitePool, user_id: &str) -> Result<Vec<HookRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM lifecycle_hooks WHERE user_id = ? ORDER BY created_at ASC",
        super::models::HOOK_COLUMNS
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// 运行期用：某个 bot 在某个用户下启用的钩子。
pub async fn list_enabled(
    pool: &SqlitePool,
    user_id: &str,
    bot_id: &str,
) -> Result<Vec<HookRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM lifecycle_hooks WHERE user_id = ? AND enabled = 1 \
           AND (bot_id IS NULL OR bot_id = ?) ORDER BY created_at ASC, id ASC",
        super::models::HOOK_COLUMNS
    ))
    .bind(user_id)
    .bind(bot_id)
    .fetch_all(pool)
    .await
}

pub async fn find_for_user(
    pool: &SqlitePool,
    hook_id: &str,
    user_id: &str,
) -> Result<Option<HookRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM lifecycle_hooks WHERE id = ? AND user_id = ?",
        super::models::HOOK_COLUMNS
    ))
    .bind(hook_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn create(
    pool: &SqlitePool,
    id: &str,
    user_id: &str,
    bot_id: Option<&str>,
    name: &str,
    kind: &str,
    events_json: &str,
    config_json: &str,
    enabled: bool,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO lifecycle_hooks(id, user_id, bot_id, name, kind, events, config_json, enabled, created_at, updated_at) \
         VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(user_id)
    .bind(bot_id)
    .bind(name)
    .bind(kind)
    .bind(events_json)
    .bind(config_json)
    .bind(if enabled { 1 } else { 0 })
    .bind(created_at)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn update(
    pool: &SqlitePool,
    hook_id: &str,
    user_id: &str,
    name: &str,
    bot_id: Option<&str>,
    events_json: &str,
    config_json: &str,
    enabled: bool,
    updated_at: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE lifecycle_hooks SET name = ?, bot_id = ?, events = ?, config_json = ?, enabled = ?, updated_at = ? \
         WHERE id = ? AND user_id = ?",
    )
    .bind(name)
    .bind(bot_id)
    .bind(events_json)
    .bind(config_json)
    .bind(if enabled { 1 } else { 0 })
    .bind(updated_at)
    .bind(hook_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// 删除钩子，连同它的投递记录。
pub async fn delete(pool: &SqlitePool, hook_id: &str, user_id: &str) -> Result<bool, sqlx::Error> {
    sqlx::query("DELETE FROM hook_deliveries WHERE hook_id = ?")
        .bind(hook_id)
        .execute(pool)
        .await?;
    let result = sqlx::query("DELETE FROM lifecycle_hooks WHERE id = ? AND user_id = ?")
        .bind(hook_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn deliveries(
    pool: &SqlitePool,
    hook_id: &str,
    user_id: &str,
    limit: i64,
) -> Result<Vec<HookDeliveryRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, event, status, response_code, error, duration_ms, created_at FROM hook_deliveries \
         WHERE hook_id = ? AND user_id = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
    )
    .bind(hook_id)
    .bind(user_id)
    .bind(limit)
    .fetch_all(pool)
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn record_delivery(
    pool: &SqlitePool,
    id: &str,
    hook_id: &str,
    user_id: &str,
    event: &str,
    status: &str,
    request_json: Option<&str>,
    response_code: Option<i64>,
    error: Option<&str>,
    duration_ms: i64,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO hook_deliveries(id, hook_id, user_id, event, status, request_json, response_code, error, duration_ms, created_at) \
         VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(hook_id)
    .bind(user_id)
    .bind(event)
    .bind(status)
    .bind(request_json)
    .bind(response_code)
    .bind(error)
    .bind(duration_ms)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 最近一次投递的 `(status, response_code, error, duration_ms)`。
pub async fn last_delivery(
    pool: &SqlitePool,
    hook_id: &str,
) -> Result<Option<(String, Option<i64>, Option<String>, i64)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT status, response_code, error, duration_ms FROM hook_deliveries WHERE hook_id = ? ORDER BY rowid DESC LIMIT 1",
    )
    .bind(hook_id)
    .fetch_optional(pool)
    .await
}

/// 可能匹配某个事件的钩子候选（启用中、bot 范围覆盖）。
///
/// **事件模式匹配留在服务层**：`event_patterns` 是钩子语义，db 层只负责把候选捞出来。
pub async fn candidates(
    pool: &SqlitePool,
    user_id: &str,
    bot_id: Option<&str>,
) -> Result<Vec<HookRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM lifecycle_hooks WHERE user_id = ? AND enabled = 1 AND (bot_id IS NULL OR bot_id = ?) ORDER BY created_at ASC, id ASC",
        crate::db::models::HOOK_COLUMNS
    ))
    .bind(user_id)
    .bind(bot_id.unwrap_or(""))
    .fetch_all(pool)
    .await
}

/// 某钩子最近一条投递的概要（webhook 钩子同步返回用）。
pub async fn latest_delivery(
    pool: &SqlitePool,
    hook_id: &str,
) -> Result<Option<(String, Option<i64>, Option<String>, i64)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT status, response_code, error, duration_ms FROM hook_deliveries WHERE hook_id = ? ORDER BY rowid DESC LIMIT 1",
    )
    .bind(hook_id)
    .fetch_optional(pool)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    async fn pool() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();
        (dir, pool)
    }

    #[tokio::test]
    async fn listing_is_scoped_and_bot_filter_includes_global_hooks() {
        let (_dir, pool) = pool().await;
        for (id, bot) in [
            ("h-global", None),
            ("h-b1", Some("b-1")),
            ("h-b2", Some("b-2")),
        ] {
            create(
                &pool,
                id,
                "u-1",
                bot,
                id,
                "webhook",
                "[]",
                "{}",
                true,
                "2024-01-01T00:00:00Z",
            )
            .await
            .unwrap();
        }

        let all = list_for_user(&pool, "u-1").await.unwrap();
        assert_eq!(all.len(), 3);
        // 别人的列不出来
        assert!(list_for_user(&pool, "u-2").await.unwrap().is_empty());
        // 运行期：b-1 用「自己的 + 全局的」
        let for_b1: Vec<String> = list_enabled(&pool, "u-1", "b-1")
            .await
            .unwrap()
            .into_iter()
            .map(|row| row.id)
            .collect();
        // 排序按 created_at（都相同）再按 id，所以是字母序。
        assert_eq!(for_b1, vec!["h-b1", "h-global"]);
    }

    #[tokio::test]
    async fn deleting_a_hook_removes_its_deliveries() {
        let (_dir, pool) = pool().await;
        create(
            &pool,
            "h-1",
            "u-1",
            None,
            "hook",
            "webhook",
            "[]",
            "{}",
            true,
            "2024-01-01T00:00:00Z",
        )
        .await
        .unwrap();
        record_delivery(
            &pool,
            "d-1",
            "h-1",
            "u-1",
            "turn.completed",
            "ok",
            None,
            Some(200),
            None,
            12,
            "2024-01-01T00:00:01Z",
        )
        .await
        .unwrap();
        assert_eq!(deliveries(&pool, "h-1", "u-1", 50).await.unwrap().len(), 1);
        assert_eq!(last_delivery(&pool, "h-1").await.unwrap().unwrap().0, "ok");

        // 别人的 id 删不动
        assert!(!delete(&pool, "h-1", "u-2").await.unwrap());
        assert!(delete(&pool, "h-1", "u-1").await.unwrap());
        assert!(
            deliveries(&pool, "h-1", "u-1", 50)
                .await
                .unwrap()
                .is_empty()
        );
    }
}
