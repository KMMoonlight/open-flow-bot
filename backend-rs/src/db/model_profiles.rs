//! `model_profiles` 表的读写。
//!
//! 字段校验与归一化（`normalize`）在 `services::model_profiles`；这里进来的已经是
//! 归一化过的 `Input`。

use sqlx::SqlitePool;

use crate::services::model_profiles::{Normalized, Profile};

const SELECT: &str = "SELECT provider, model, reasoning_effort, context_window, max_output_tokens, supports_images, created_at, updated_at FROM model_profiles";

pub async fn list(pool: &SqlitePool) -> Result<Vec<Profile>, sqlx::Error> {
    sqlx::query_as(&format!("{SELECT} ORDER BY provider, model"))
        .fetch_all(pool)
        .await
}

pub async fn find(
    pool: &SqlitePool,
    provider: &str,
    model: &str,
) -> Result<Option<Profile>, sqlx::Error> {
    sqlx::query_as(&format!("{SELECT} WHERE provider = ? AND model = ?"))
        .bind(provider)
        .bind(model)
        .fetch_optional(pool)
        .await
}

pub(crate) async fn upsert(
    pool: &SqlitePool,
    input: &Normalized,
    now: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO model_profiles(provider, model, reasoning_effort, context_window, max_output_tokens, supports_images, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(provider, model) DO UPDATE SET reasoning_effort = excluded.reasoning_effort, context_window = excluded.context_window, max_output_tokens = excluded.max_output_tokens, supports_images = excluded.supports_images, updated_at = excluded.updated_at",
    )
    .bind(&input.provider)
    .bind(&input.model)
    .bind(&input.reasoning_effort)
    .bind(input.context_window)
    .bind(input.max_output_tokens)
    .bind(if input.supports_images { 1 } else { 0 })
    .bind(now)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete(pool: &SqlitePool, provider: &str, model: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM model_profiles WHERE provider = ? AND model = ?")
        .bind(provider)
        .bind(model)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}
