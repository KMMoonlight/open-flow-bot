use std::collections::HashMap;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rand::RngCore;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, SqlitePool};

use crate::db::now_iso;

#[derive(Clone)]
pub struct SecretStore {
    db: SqlitePool,
    ciphers: HashMap<String, Aes256Gcm>,
    current_id: Option<String>,
}

#[derive(Clone, Debug, FromRow)]
pub struct SecretRow {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub value_nonce: String,
    pub value_ciphertext: String,
    pub key_id: String,
    pub created_at: String,
    pub updated_at: String,
}

/// 写入密钥后的回执（不回明文）。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SecretWritten {
    pub name: String,
    pub key_id: String,
    pub updated_at: String,
}

/// 密钥条目的对外形状：只有元数据，明文从不返回。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SecretResponse {
    pub name: String,
    /// 当前加密所用密钥的标识（轮换后变化）。
    pub key_id: String,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&SecretRow> for SecretResponse {
    fn from(row: &SecretRow) -> Self {
        Self {
            name: row.name.clone(),
            key_id: row.key_id.clone(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
        }
    }
}

impl SecretStore {
    pub fn new(db: SqlitePool, current: Option<&str>, previous: Option<&str>) -> Self {
        let mut ciphers = HashMap::new();
        let mut current_id = None;
        if let Some(key) = current.and_then(parse_key) {
            let id = key_id(&key);
            ciphers.insert(
                id.clone(),
                Aes256Gcm::new_from_slice(&key).expect("valid key"),
            );
            current_id = Some(id);
        }
        if let Some(key) = previous.and_then(parse_key) {
            let id = key_id(&key);
            ciphers
                .entry(id)
                .or_insert_with(|| Aes256Gcm::new_from_slice(&key).expect("valid key"));
        }
        Self {
            db,
            ciphers,
            current_id,
        }
    }

    pub fn enabled(&self) -> bool {
        self.current_id.is_some()
    }

    pub async fn put(
        &self,
        user_id: &str,
        name: &str,
        value: &str,
    ) -> Result<SecretWritten, String> {
        let current_id = self
            .current_id
            .as_deref()
            .ok_or("secret vault is disabled; set SECRETS_KEY")?;
        if value.is_empty() {
            return Err("secret value is empty".into());
        }
        let cipher = self
            .ciphers
            .get(current_id)
            .ok_or("secret vault is not initialized")?;
        let mut nonce_bytes = [0u8; 12];
        rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, value.as_bytes())
            .map_err(|_| "encrypt secret failed".to_string())?;
        let now = now_iso();
        let id = uuid::Uuid::new_v4().simple().to_string();
        sqlx::query(
            "INSERT INTO secrets(id, user_id, name, value_nonce, value_ciphertext, key_id, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(user_id, name) DO UPDATE SET value_nonce = excluded.value_nonce, value_ciphertext = excluded.value_ciphertext, key_id = excluded.key_id, updated_at = excluded.updated_at",
        )
        .bind(&id)
        .bind(user_id)
        .bind(name)
        .bind(STANDARD.encode(nonce_bytes))
        .bind(STANDARD.encode(ciphertext))
        .bind(current_id)
        .bind(&now)
        .bind(&now)
        .execute(&self.db)
        .await
        .map_err(|error| error.to_string())?;
        Ok(SecretWritten {
            name: name.to_string(),
            key_id: current_id.to_string(),
            updated_at: now,
        })
    }

    pub async fn get(&self, user_id: &str, name: &str) -> Result<Option<String>, String> {
        let row: Option<SecretRow> = sqlx::query_as(&format!(
            "SELECT {} FROM secrets WHERE user_id = ? AND name = ?",
            crate::db::models::SECRET_COLUMNS
        ))
        .bind(user_id)
        .bind(name)
        .fetch_optional(&self.db)
        .await
        .map_err(|error| error.to_string())?;
        let Some(row) = row else {
            return Ok(None);
        };
        let (plaintext, _) = self.decrypt_row(&row)?;
        String::from_utf8(plaintext)
            .map(Some)
            .map_err(|_| "secret is not UTF-8".to_string())
    }

    /// 列出条目（只回元数据，**不回明文**）。
    pub async fn list(&self, user_id: &str) -> Result<Vec<SecretResponse>, String> {
        let rows: Vec<SecretRow> = sqlx::query_as(&format!(
            "SELECT {} FROM secrets WHERE user_id = ? ORDER BY name ASC",
            crate::db::models::SECRET_COLUMNS
        ))
        .bind(user_id)
        .fetch_all(&self.db)
        .await
        .map_err(|error| error.to_string())?;
        Ok(rows.iter().map(SecretResponse::from).collect())
    }

    pub async fn rotate(&self, user_id: &str) -> Result<u64, String> {
        let current_id = self
            .current_id
            .as_deref()
            .ok_or("secret vault is disabled; set SECRETS_KEY")?;
        let cipher = self
            .ciphers
            .get(current_id)
            .ok_or("secret vault is not initialized")?;
        let rows: Vec<SecretRow> = sqlx::query_as(&format!(
            "SELECT {} FROM secrets WHERE user_id = ?",
            crate::db::models::SECRET_COLUMNS
        ))
        .bind(user_id)
        .fetch_all(&self.db)
        .await
        .map_err(|error| error.to_string())?;
        let mut rotated = 0;
        for row in rows {
            let (plaintext, _) = self.decrypt_row(&row)?;
            let mut nonce_bytes = [0u8; 12];
            rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
            let nonce = Nonce::from_slice(&nonce_bytes);
            let ciphertext = cipher
                .encrypt(nonce, plaintext.as_slice())
                .map_err(|_| "encrypt secret failed".to_string())?;
            sqlx::query(
                "UPDATE secrets SET value_nonce = ?, value_ciphertext = ?, key_id = ?, updated_at = ? WHERE id = ?",
            )
            .bind(STANDARD.encode(nonce_bytes))
            .bind(STANDARD.encode(ciphertext))
            .bind(current_id)
            .bind(now_iso())
            .bind(&row.id)
            .execute(&self.db)
            .await
            .map_err(|error| error.to_string())?;
            rotated += 1;
        }
        Ok(rotated)
    }

    pub async fn delete(&self, user_id: &str, name: &str) -> Result<bool, String> {
        let result = sqlx::query("DELETE FROM secrets WHERE user_id = ? AND name = ?")
            .bind(user_id)
            .bind(name)
            .execute(&self.db)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.rows_affected() == 1)
    }

    fn decrypt_row(&self, row: &SecretRow) -> Result<(Vec<u8>, bool), String> {
        let current_id = self.current_id.as_deref().unwrap_or_default();
        let (cipher, used_current) = if let Some(cipher) = self.ciphers.get(&row.key_id) {
            (cipher, row.key_id == current_id)
        } else if row.key_id == "legacy" {
            (
                self.ciphers
                    .get(current_id)
                    .ok_or("secret key is not available")?,
                true,
            )
        } else {
            return Err(format!("secret key {} is not configured", row.key_id));
        };
        let nonce = STANDARD
            .decode(&row.value_nonce)
            .map_err(|_| "invalid secret nonce".to_string())?;
        let ciphertext = STANDARD
            .decode(&row.value_ciphertext)
            .map_err(|_| "invalid secret ciphertext".to_string())?;
        let plaintext = cipher
            .decrypt(Nonce::from_slice(&nonce), ciphertext.as_ref())
            .map_err(|_| "decrypt secret failed".to_string())?;
        Ok((plaintext, used_current))
    }
}

fn parse_key(value: &str) -> Option<Vec<u8>> {
    let value = value.trim();
    if value.len() == 64 && value.chars().all(|character| character.is_ascii_hexdigit()) {
        return (0..32)
            .map(|index| u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).ok())
            .collect();
    }
    let bytes = STANDARD.decode(value).ok()?;
    (bytes.len() == 32).then_some(bytes)
}

fn key_id(key: &[u8]) -> String {
    let digest = Sha256::digest(key);
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_base64_keys_are_accepted() {
        let hex = "00".repeat(32);
        assert!(parse_key(&hex).is_some());
        let b64 = STANDARD.encode([7u8; 32]);
        assert_eq!(parse_key(&b64).unwrap().len(), 32);
    }
}

#[cfg(test)]
mod rotation_tests {
    use super::*;
    use crate::config::Config;
    use tempfile::TempDir;

    #[tokio::test]
    async fn rotation_reencrypts_with_new_key() {
        let dir = TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let db = crate::db::connect(&config).await.unwrap();
        let key_a = STANDARD.encode([1u8; 32]);
        let key_b = STANDARD.encode([2u8; 32]);
        let first = SecretStore::new(db.clone(), Some(&key_a), None);
        first.put("user", "token", "hello").await.unwrap();

        let transitional = SecretStore::new(db.clone(), Some(&key_b), Some(&key_a));
        assert_eq!(
            transitional.get("user", "token").await.unwrap().as_deref(),
            Some("hello")
        );
        assert_eq!(transitional.rotate("user").await.unwrap(), 1);

        let after = SecretStore::new(db, Some(&key_b), None);
        assert_eq!(
            after.get("user", "token").await.unwrap().as_deref(),
            Some("hello")
        );
    }
}
