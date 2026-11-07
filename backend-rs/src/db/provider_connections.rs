//! `provider_connections` 与 `provider_oauth` 的存在性查询。
//!
//! 校验规则（endpoint 命名、切换 base_url 必须换 key 等）在
//! `services::provider_connections`；这里只回答"这一行在不在"。

use sqlx::SqlitePool;

/// 连接是否已存在。
pub async fn connection_exists(pool: &SqlitePool, name: &str) -> Result<bool, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT name FROM provider_connections WHERE name = ?")
            .bind(name)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}

/// 这个名字是否已被某个 OAuth 配置占用（两张表共享命名空间）。
pub async fn oauth_taken(pool: &SqlitePool, provider: &str) -> Result<bool, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT provider FROM provider_oauth WHERE provider = ?")
            .bind(provider)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}

/// 一条连接的可写字段。
///
/// 六个 `&str` 平铺成参数时，把 `base_url` 和 `api_version` 写反编译器和测试都不会报；
/// 用结构体让字段名成为契约。
pub struct ConnectionWrite<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub base_url: &'a str,
    pub model: &'a str,
    pub api_version: &'a str,
    /// 0/1（库里就是这么存的）。
    pub enabled: i64,
    pub now: &'a str,
}

/// 写入一条连接。
pub async fn insert(pool: &SqlitePool, write: ConnectionWrite<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO provider_connections(name, kind, base_url, model, api_version, enabled, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(write.name)
    .bind(write.kind)
    .bind(write.base_url)
    .bind(write.model)
    .bind(write.api_version)
    .bind(write.enabled)
    .bind(write.now)
    .bind(write.now)
    .execute(pool)
    .await?;
    Ok(())
}

/// 改一条连接的可变字段（`name` 是定位条件，其余是值）。
pub async fn update(pool: &SqlitePool, write: ConnectionWrite<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE provider_connections SET kind = ?, base_url = ?, model = ?, api_version = ?, enabled = ?, updated_at = ? WHERE name = ?",
    )
    .bind(write.kind)
    .bind(write.base_url)
    .bind(write.model)
    .bind(write.api_version)
    .bind(write.enabled)
    .bind(write.now)
    .bind(write.name)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete(pool: &SqlitePool, name: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM provider_connections WHERE name = ?")
        .bind(name)
        .execute(pool)
        .await?;
    Ok(())
}
const SELECT: &str = "SELECT name, kind, base_url, model, api_version, enabled, created_at, updated_at FROM provider_connections";

pub async fn list(
    pool: &SqlitePool,
) -> Result<Vec<crate::services::provider_connections::Connection>, sqlx::Error> {
    sqlx::query_as(&format!("{SELECT} ORDER BY name ASC"))
        .fetch_all(pool)
        .await
}

pub async fn find(
    pool: &SqlitePool,
    name: &str,
) -> Result<Option<crate::services::provider_connections::Connection>, sqlx::Error> {
    sqlx::query_as(&format!("{SELECT} WHERE name = ?"))
        .bind(name)
        .fetch_optional(pool)
        .await
}
