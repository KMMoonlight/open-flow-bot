//! `pairing_codes` 表，外加配对时需要的用户/设备查询。
//!
//! 有效期判断、错误文案、token 生成与哈希都在 `services::pairing`；这里只负责语句。

use sqlx::SqlitePool;

/// 这个用户存在且未被禁用。
pub async fn user_is_active(pool: &SqlitePool, user_id: &str) -> Result<bool, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT id FROM users WHERE id = ? AND disabled_at IS NULL")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}

pub async fn insert_code(
    pool: &SqlitePool,
    code: &str,
    user_id: &str,
    created_at: &str,
    expires_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO pairing_codes(code, user_id, created_at, expires_at) VALUES(?, ?, ?, ?)",
    )
    .bind(code)
    .bind(user_id)
    .bind(created_at)
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 配对码的校验所需字段：过期时间、是否已用、属于谁。
pub async fn find_code(
    pool: &SqlitePool,
    code: &str,
) -> Result<Option<(String, Option<String>, String)>, sqlx::Error> {
    let row: Option<(String, Option<String>, String)> =
        sqlx::query_as("SELECT expires_at, used_at, user_id FROM pairing_codes WHERE code = ?")
            .bind(code)
            .fetch_optional(pool)
            .await?;
    Ok(row)
}

/// 抢占一个配对码：只有**还没被用过**的那一次更新会成功。
///
/// 返回 `false` 表示已被别的请求抢先用掉——这是并发下的正常路径。
pub async fn claim_code(pool: &SqlitePool, code: &str, used_at: &str) -> Result<bool, sqlx::Error> {
    let result =
        sqlx::query("UPDATE pairing_codes SET used_at = ? WHERE code = ? AND used_at IS NULL")
            .bind(used_at)
            .bind(code)
            .execute(pool)
            .await?;
    Ok(result.rows_affected() == 1)
}
