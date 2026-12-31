use sqlx::SqlitePool;

use crate::services::model_profiles::{Normalized, Profile};

const SELECT: &str = "SELECT provider, model, reasoning_effort, context_window, max_output_tokens, CASE WHEN images_auto = 0 THEN supports_images END AS supports_images, supports_reasoning, efforts, supports_tools, created_at, updated_at FROM model_profiles";

pub async fn list<'e>(
    pool: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
) -> Result<Vec<Profile>, sqlx::Error> {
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
        "INSERT INTO model_profiles(provider, model, reasoning_effort, context_window, max_output_tokens, supports_images, images_auto, supports_reasoning, efforts, supports_tools, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(provider, model) DO UPDATE SET reasoning_effort = excluded.reasoning_effort, context_window = excluded.context_window, max_output_tokens = excluded.max_output_tokens, supports_images = excluded.supports_images, images_auto = excluded.images_auto, supports_reasoning = excluded.supports_reasoning, efforts = excluded.efforts, supports_tools = excluded.supports_tools, updated_at = excluded.updated_at",
    )
    .bind(&input.provider)
    .bind(&input.model)
    .bind(&input.reasoning_effort)
    .bind(input.context_window)
    .bind(input.max_output_tokens)
    .bind(input.supports_images.unwrap_or(true))
    .bind(input.supports_images.is_none())
    .bind(input.supports_reasoning)
    .bind(input.efforts.as_ref().map(sqlx::types::Json))
    .bind(input.supports_tools)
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
