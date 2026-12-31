mod delivery;
pub mod documents;
use crate::{
    auth::Device,
    config::Config,
    db::{
        self,
        reports::{self as store, *},
    },
    error::{ApiError, ApiResult},
    services::{audit, secrets::SecretStore},
    state::AppState,
};
pub use delivery::DraftChange;
use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};
use std::sync::Arc;

pub struct Context {
    db: SqlitePool,
    config: Arc<Config>,
    secrets: SecretStore,
}
impl From<&AppState> for Context {
    fn from(s: &AppState) -> Self {
        Self {
            db: s.db.clone(),
            config: s.config.clone(),
            secrets: s.secrets.clone(),
        }
    }
}
fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
fn bad(value: &str) -> ApiError {
    ApiError::BadRequest(value.into())
}
fn vault() -> ApiError {
    ApiError::ServiceUnavailable("请核对凭证服务并重新授权".into())
}
fn scope(u: &str) -> String {
    format!("weekly:{u}")
}
async fn log(
    db: &mut SqliteConnection,
    u: &str,
    device: Option<&str>,
    target: &str,
    action: &str,
    revision: i64,
) -> ApiResult<()> {
    audit::record_scoped(
        db,
        device,
        Some(u),
        None,
        "weekly.report",
        Some(target),
        serde_json::json!({"action":action,"revision":revision}),
    )
    .await?;
    Ok(())
}
async fn link(db: &mut SqliteConnection, u: &str, id: &str, kind: &str) -> ApiResult<ReportLink> {
    let item: ReportLink = store::get(db, u, id).await?;
    if item.kind != kind || !item.active {
        return Err(ApiError::Forbidden("请重新授权文档连接".into()));
    }
    store::bot(db, u, &item.bot_id).await?;
    Ok(item)
}
#[derive(Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct LinkChange {
    pub account: Option<String>,
    pub action: String,
    pub id: Option<String>,
    pub revision: Option<i64>,
    pub bot_id: Option<String>,
    pub kind: Option<String>,
    pub scope: Option<String>,
    pub token: Option<String>,
}
impl Context {
    fn allow(&self, u: &str, feature: &str) -> ApiResult<()> {
        if self.config.permits(feature, u) {
            Ok(())
        } else {
            Err(ApiError::Forbidden("当前账号仅可查看投递历史".into()))
        }
    }
    async fn token(&self, u: &str, l: &ReportLink) -> ApiResult<String> {
        self.secrets
            .get(&scope(u), &l.id)
            .await
            .map_err(|_| vault())?
            .ok_or_else(vault)
    }
    pub async fn connection(&self, device: &Device, c: LinkChange) -> ApiResult<ReportLink> {
        let u = &device.user_id;
        let mut item = if let Some(existing) = &c.id {
            let item: ReportLink = store::get(&mut *self.db.acquire().await?, u, existing).await?;
            if Some(item.revision) != c.revision {
                return Err(store::changed());
            }
            item
        } else {
            if c.action != "connect" {
                return Err(bad("请先选择服务"));
            }
            let kind = c.kind.ok_or_else(store::missing)?;
            let raw = c.scope.unwrap_or_default();
            let name = match kind.as_str() {
                "webdav" => documents::folder(&raw)?,
                _ => return Err(bad("请选择文档目录")),
            };
            ReportLink {
                service: Some(documents::root()?.to_string()),
                id: id(),
                kind,
                scope: name,
                account: String::new(),
                bot_id: c.bot_id.ok_or_else(store::missing)?,
                revision: 0,
                active: false,
                checked_at: String::new(),
                result: String::new(),
            }
        };
        let mut problem = None;
        let mut credential = None;
        let revoke = matches!(c.action.as_str(), "disconnect");
        if !revoke {
            match item.kind.as_str() {
                "webdav" => self.allow(u, "webdav_documents")?,
                _ => return Err(bad("此连接仅可断开")),
            }
            store::bot(&mut *self.db.acquire().await?, u, &item.bot_id).await?;
            if !matches!(c.action.as_str(), "test" | "connect")
                || c.action == "test" && !item.active
            {
                return Err(store::changed());
            }
            let secret = if c.action == "connect" {
                let account = c
                    .account
                    .as_deref()
                    .unwrap_or(&item.account)
                    .trim()
                    .to_owned();
                if account.is_empty()
                    || account.len() > 128
                    || account.contains([':', '/', '\\'])
                    || account.chars().any(char::is_control)
                {
                    return Err(bad("请填写服务账号"));
                }
                if !item.account.is_empty() && item.account != account {
                    return Err(bad("请为新账号创建连接"));
                }
                item.account = account;
                c.token.unwrap_or_default()
            } else {
                self.token(u, &item).await?
            };
            match documents::verify(&item, &secret).await {
                Ok(()) => {
                    item.result = "已核对账号和文档目录".into();
                    if c.action == "connect" {
                        credential = Some(secret);
                    }
                }
                Err(e) if c.action == "test" => {
                    if matches!(e, ApiError::Forbidden(_)) {
                        item.active = false;
                    }
                    item.result = e.to_string();
                    problem = Some(e);
                }
                Err(e) => return Err(e),
            }
            if problem.is_none() {
                item.active = true
            }
        } else {
            item.active = false;
            item.result = "已断开".into();
        }
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        if item.revision > 0 {
            let current: ReportLink = store::get(&mut tx, u, &item.id).await?;
            if current.revision != item.revision {
                return Err(store::changed());
            }
        }
        if item.active {
            store::bot(&mut tx, u, &item.bot_id).await?
        }
        if !item.active {
            store::revoke(&mut tx, u, &item.id).await?;
            store::remove_secret(&mut tx, u, &item.id).await?;
        }
        if let Some(secret) = credential {
            self.secrets
                .put_in(&mut *tx, &scope(u), &item.id, &secret)
                .await
                .map_err(|_| vault())?;
        }
        if c.action != "test" || !item.active {
            item.revision += 1;
        }
        item.checked_at = db::now_iso();
        store::save(&mut tx, u, &item).await?;
        log(
            &mut tx,
            u,
            Some(&device.id),
            &item.id,
            &c.action,
            item.revision,
        )
        .await?;
        tx.commit().await?;
        crate::services::alerts::Alert::Connection
            .set(&self.db, Some(&self.config), u, &item.id, problem.is_some())
            .await;
        if let Some(e) = problem {
            return Err(e);
        }
        Ok(item)
    }
}
