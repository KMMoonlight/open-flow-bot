use chrono::{Duration, Utc};
use rand::Rng;
use rand::distributions::Alphanumeric;
use sqlx::SqlitePool;

use crate::auth::{Device, hash_token};
use crate::db::now_iso;
use crate::error::ApiError;

const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

pub fn new_pairing_code() -> String {
    let mut rng = rand::thread_rng();
    (0..6)
        .map(|_| CODE_ALPHABET[rng.gen_range(0..CODE_ALPHABET.len())] as char)
        .collect()
}

pub fn new_token() -> String {
    let mut rng = rand::thread_rng();
    (0..43).map(|_| rng.sample(Alphanumeric) as char).collect()
}

pub async fn create_pairing_code(db: &SqlitePool, ttl_minutes: i64) -> Result<String, ApiError> {
    let code = new_pairing_code();
    let created = Utc::now();
    let expires = created + Duration::minutes(ttl_minutes);
    sqlx::query("INSERT INTO pairing_codes(code, created_at, expires_at) VALUES(?, ?, ?)")
        .bind(&code)
        .bind(created.to_rfc3339())
        .bind(expires.to_rfc3339())
        .execute(db)
        .await?;
    Ok(code)
}

pub async fn consume_pairing_code(
    db: &SqlitePool,
    code: &str,
    device_name: &str,
    platform: &str,
) -> Result<(Device, String), ApiError> {
    let normalized = code.trim().to_ascii_uppercase();
    let row: Option<(String, String, Option<String>)> =
        sqlx::query_as("SELECT code, expires_at, used_at FROM pairing_codes WHERE code = ?")
            .bind(&normalized)
            .fetch_optional(db)
            .await?;
    let Some((_, expires_at, used_at)) = row else {
        return Err(ApiError::Unauthorized(
            "invalid or expired pairing code".into(),
        ));
    };
    if used_at.is_some() || expires_at < now_iso() {
        return Err(ApiError::Unauthorized(
            "invalid or expired pairing code".into(),
        ));
    }

    let claimed =
        sqlx::query("UPDATE pairing_codes SET used_at = ? WHERE code = ? AND used_at IS NULL")
            .bind(now_iso())
            .bind(&normalized)
            .execute(db)
            .await?;
    if claimed.rows_affected() != 1 {
        return Err(ApiError::Unauthorized(
            "invalid or expired pairing code".into(),
        ));
    }

    let device_id = uuid::Uuid::new_v4().simple().to_string();
    let token = new_token();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO devices(id, name, platform, token_hash, created_at, last_seen_at) VALUES(?, ?, ?, ?, ?, ?)",
    )
    .bind(&device_id)
    .bind(device_name.trim())
    .bind(platform.trim())
    .bind(hash_token(&token))
    .bind(&created)
    .bind(&created)
    .execute(db)
    .await?;
    let _ = sqlx::query(
        "INSERT INTO audit_log(device_id, action, target, detail_json, created_at) VALUES(?, 'device.paired', ?, ?, ?)",
    )
    .bind(&device_id)
    .bind(&device_id)
    .bind(serde_json::json!({"platform": platform.trim()}).to_string())
    .bind(&created)
    .execute(db)
    .await;

    let device: Device = sqlx::query_as("SELECT * FROM devices WHERE id = ?")
        .bind(&device_id)
        .fetch_one(db)
        .await?;
    Ok((device, token))
}
