mod actions;
mod recall;
mod sync;
use crate::{
    auth::Device,
    config::Config,
    db::{
        self,
        memory_control::{self as store, MemoryDestination, MemoryGrant, MemoryOrigin, Rule},
        now_iso,
    },
    error::{ApiError, ApiResult},
    services::{
        audit,
        memories::{MemoryHit, MemoryResponse, MemoryRow, MemoryService, check_content},
        memory::MemoryStore,
    },
};
pub use recall::{Batch, prepare};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::sync::Arc;
use ts_rs::TS;
fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
pub(crate) fn fingerprint(text: &str) -> String {
    let text: String = text
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
fn text(raw: &str) -> ApiResult<String> {
    let s = raw.trim();
    if s.is_empty() || s.chars().count() > 4000 || check_content(s).is_err() {
        return Err(ApiError::BadRequest(
            "请用 1 至 4000 字概括个人偏好或事实".into(),
        ));
    }
    Ok(s.to_string())
}
fn date(value: Option<&str>) -> ApiResult<Option<String>> {
    value
        .filter(|s| !s.is_empty())
        .map(|s| {
            chrono::DateTime::parse_from_rfc3339(s)
                .map(|t| {
                    t.with_timezone(&chrono::Utc)
                        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                })
                .map_err(|_| ApiError::BadRequest("请核对生效时间和时区".into()))
        })
        .transpose()
}
#[derive(Serialize, TS)]
pub struct ManagedMemory {
    pub entry: MemoryResponse,
    pub bot_id: String,
    pub revision: i64,
    pub confirmed_at: Option<String>,
    pub last_used_at: Option<String>,
    pub valid_from: Option<String>,
    pub expires_at: Option<String>,
    pub state: String,
    pub replaces_id: Option<String>,
    pub history: Vec<MemoryOrigin>,
    pub scope: Vec<MemoryGrant>,
    pub syncing: bool,
}
#[derive(Serialize, TS)]
pub struct MemoryCenter {
    pub entries: Vec<ManagedMemory>,
    pub destinations: Vec<MemoryDestination>,
    pub revision: i64,
    pub inject: bool,
    pub available: bool,
    pub pending_sync: usize,
    pub external: bool,
}
#[derive(Deserialize, TS, Default)]
#[serde(deny_unknown_fields)]
pub struct MemoryEdit {
    pub action: String,
    pub bot_id: Option<String>,
    pub id: Option<String>,
    pub revision: Option<i64>,
    pub content: Option<String>,
    pub confirm: Option<bool>,
    pub inject: Option<bool>,
    pub valid_from: Option<String>,
    pub expires_at: Option<String>,
    pub scope: Option<Vec<MemoryGrant>>,
}
#[derive(Serialize, TS)]
pub struct MemoryReceipt {
    pub id: Option<String>,
    pub pending: bool,
    pub changed: usize,
}
fn new_rule(
    u: &str,
    b: &str,
    content: String,
    source: &str,
    conv: Option<&str>,
    pending: bool,
) -> Rule {
    let now = now_iso();
    Rule {
        row: MemoryRow {
            id: id(),
            user_id: u.into(),
            bot_id: b.into(),
            content,
            source: source.into(),
            source_conversation_id: conv.map(str::to_owned),
            embedding_json: None,
            embedding_model: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        },
        revision: 1,
        confirmed_at: (!pending && source == "manual").then_some(now),
        valid_from: None,
        expires_at: None,
        last_used_at: None,
        pending,
        replaces_id: None,
        replaces_revision: None,
    }
}
impl MemoryService {
    pub async fn controlled(&self, user: &str) -> ApiResult<bool> {
        Ok(self.config.permits("memory_control", user) || store::managed(&self.db, user).await?)
    }
    pub(super) async fn init_memory(&self, u: &str, b: &str) -> ApiResult<()> {
        if store::imported(&self.db, b).await? {
            return Ok(());
        }
        db::bots::bot_for_user(&self.db, b, u)
            .await?
            .ok_or_else(store::missing)?;
        let path = self.config.memory_path_for_bot(b);
        let entries = if std::fs::symlink_metadata(&path)
            .is_ok_and(|m| m.is_file() && m.len() < 128 * 1024)
        {
            MemoryStore::new(path, None).entries()
        } else {
            vec![]
        };
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        store::init(&mut tx, u).await?;
        if store::mark_imported(&mut tx, b).await? && !entries.is_empty() {
            let mut rows = store::all(&mut tx, u, Some(b)).await?;
            for raw in entries {
                let Ok(value) = text(&raw) else { continue };
                if !rows.iter().any(|r| r.row.content == value)
                    && !store::suppressed(&mut tx, u, b, &fingerprint(&value)).await?
                {
                    let rule = new_rule(u, b, value, "unknown", None, false);
                    store::save(&mut tx, &rule, &[], None).await?;
                    rows.push(rule);
                }
            }
        }
        tx.commit().await?;
        Ok(())
    }
    pub async fn center(&self, d: &Device) -> ApiResult<MemoryCenter> {
        let u = &d.user_id;
        if !self.controlled(u).await? {
            return Err(ApiError::Forbidden("当前账号未启用记忆管理接口".into()));
        }
        for b in db::bots::list_bots(&self.db, u, false).await? {
            self.init_memory(u, &b.id).await?;
        }
        let mut tx = self.db.begin().await?;
        let (inject, revision) = store::prefs(&mut tx, u).await?;
        let mut entries = vec![];
        let now = now_iso();
        let pending = store::pending(&mut tx, u).await?;
        for r in store::all(&mut tx, u, None).await? {
            let state = if r.pending {
                "pending"
            } else if r.expires_at.as_ref().is_some_and(|t| t <= &now) {
                "expired"
            } else if r.valid_from.as_ref().is_some_and(|t| t > &now) {
                "scheduled"
            } else {
                "active"
            };
            entries.push(ManagedMemory {
                entry: MemoryResponse::new(&r.row, None),
                bot_id: r.row.bot_id.clone(),
                revision: r.revision,
                confirmed_at: r.confirmed_at,
                last_used_at: r.last_used_at,
                valid_from: r.valid_from,
                expires_at: r.expires_at,
                state: state.into(),
                replaces_id: r.replaces_id,
                scope: store::grants(&mut tx, &r.row.id).await?,
                history: store::changes(&mut tx, &r.row.id).await?,
                syncing: pending.iter().any(|job| job.memory_id == r.row.id),
            });
        }
        let destinations = if self.config.teams_for(u) {
            store::destinations(&mut tx, u).await?
        } else {
            vec![]
        };
        tx.commit().await?;
        Ok(MemoryCenter {
            entries,
            destinations,
            revision,
            inject,
            available: self.config.permits("memory_control", u),
            pending_sync: pending.len(),
            external: self.provider.enabled(),
        })
    }
    pub async fn edit(&self, d: &Device, e: MemoryEdit) -> ApiResult<MemoryReceipt> {
        if !self.controlled(&d.user_id).await? {
            return Err(store::missing());
        }
        let u = &d.user_id;
        let mut result = MemoryReceipt {
            id: None,
            pending: false,
            changed: 1,
        };
        match e.action.as_str() {
            "sync" => {
                result.changed = self.flush(u).await?;
            }
            "reindex" => {
                result.changed = self.reindex(u).await?;
            }
            "inject" => {
                let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
                store::toggle(
                    &mut tx,
                    u,
                    e.revision.ok_or_else(store::stale)?,
                    e.inject.ok_or_else(store::stale)?,
                )
                .await?;
                tx.commit().await?;
            }
            "create" => {
                let b = e.bot_id.as_deref().ok_or_else(store::missing)?;
                let rule = self
                    .propose(
                        u,
                        b,
                        e.content.as_deref().unwrap_or_default(),
                        "manual",
                        None,
                        None,
                        e.expires_at.as_deref(),
                    )
                    .await?;
                result.id = Some(rule.row.id);
                result.pending = rule.pending;
            }
            "confirm" | "edit" | "remove" => {
                let row = self.commit_memory(u, Some(&d.id), &e).await?;
                result.id = Some(row.id);
            }
            _ => return Err(store::stale()),
        }
        Ok(result)
    }
}
