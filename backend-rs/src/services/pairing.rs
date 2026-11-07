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
    create_pairing_code_for_user(db, "default", ttl_minutes).await
}

pub async fn create_pairing_code_for_user(
    db: &SqlitePool,
    user_id: &str,
    ttl_minutes: i64,
) -> Result<String, ApiError> {
    if !crate::db::pairing::user_is_active(db, user_id).await? {
        return Err(ApiError::NotFound("user not found or disabled".into()));
    }
    let code = new_pairing_code();
    let created = Utc::now();
    let expires = created + Duration::minutes(ttl_minutes);
    crate::db::pairing::insert_code(
        db,
        &code,
        user_id,
        &created.to_rfc3339(),
        &expires.to_rfc3339(),
    )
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
    let row = crate::db::pairing::find_code(db, &normalized).await?;
    let Some((expires_at, used_at, user_id)) = row else {
        return Err(ApiError::Unauthorized(
            "invalid or expired pairing code".into(),
        ));
    };
    if used_at.is_some() || expires_at < now_iso() {
        return Err(ApiError::Unauthorized(
            "invalid or expired pairing code".into(),
        ));
    }

    if !crate::db::pairing::claim_code(db, &normalized, &now_iso()).await? {
        return Err(ApiError::Unauthorized(
            "invalid or expired pairing code".into(),
        ));
    }

    let device_id = uuid::Uuid::new_v4().simple().to_string();
    let token = new_token();
    let created = now_iso();
    crate::db::devices::create(
        db,
        &device_id,
        &user_id,
        device_name.trim(),
        platform.trim(),
        &hash_token(&token),
        &created,
    )
    .await?;
    // 用 `audit::record` 而不是手写 INSERT：它会按 `user_id` 从设备反查（我们刚插入的
    // 这条设备，值相同）、走 `redact::redact` 脱敏 detail。**已核对这三处差异**：
    // `bot_id` 两边都是 NULL；`detail_json` 的 payload 是 `{platform, user_id}`，
    // 不匹配任何脱敏模式（bearer / sk- / AKIA / gh* / 私钥）也无环境密钥值，
    // 输出逐字相同；`created_at` 差在毫秒级。
    let _ = crate::services::audit::record(
        db,
        Some(&device_id),
        "device.paired",
        Some(&device_id),
        serde_json::json!({"platform": platform.trim(), "user_id": user_id}),
    )
    .await;

    let device: Device = sqlx::query_as(&format!(
        "SELECT {} FROM devices WHERE id = ?",
        crate::db::models::DEVICE_COLUMNS
    ))
    .bind(&device_id)
    .fetch_one(db)
    .await?;
    Ok((device, token))
}
