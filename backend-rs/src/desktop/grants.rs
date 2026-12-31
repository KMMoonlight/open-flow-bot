use crate::{agent::runtime::TURN_CREATE_LOCK, config::Config, db, state::AppState};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::PathBuf,
    sync::{OnceLock, RwLock},
};
use tokio::sync::RwLock as AsyncLock;

#[cfg(target_os = "macos")]
mod directory;

const PREFIX: &str = "wency-project-";
static STORE: OnceLock<Store> = OnceLock::new();
pub(crate) static ACCESS: AsyncLock<()> = AsyncLock::const_new(());

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Identity {
    device: u64,
    inode: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    id: Identity,
    digest: Option<String>,
    mode: u32,
}

#[derive(Clone, Serialize, Deserialize)]
struct Grant {
    root: PathBuf,
    id: Identity,
    scope: String,
    copy_id: Identity,
    access: String,
    entries: BTreeMap<PathBuf, Entry>,
    #[serde(default)]
    temporary: bool,
}

impl Grant {
    fn info(&self) -> Value {
        json!({
            "name":self.root.file_name().and_then(|n|n.to_str()),
            "access":self.access,
            "scope":self.scope,
            "path":self.root,
            "temporary":self.temporary,
            "files":self.entries.values().filter(|v|v.digest.is_some()).count()
        })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Folders {
    active: Option<String>,
    folders: Vec<Grant>,
}

impl Folders {
    fn selected(&self) -> Option<&Grant> {
        self.folders
            .iter()
            .find(|g| Some(&g.scope) == self.active.as_ref())
    }

    fn status(&self) -> Value {
        let mut info = self.selected().map_or(json!({}), Grant::info);
        info["folders"] = json!(self.folders.iter().map(Grant::info).collect::<Vec<_>>());
        info
    }
}

type Grants = BTreeMap<String, Folders>;

fn load_grants(base: &std::path::Path) -> Result<Grants> {
    let path = base.join("workspace-grants.json");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Grants::new()),
        Err(e) => return Err(e.into()),
    };
    if let Ok(map) = serde_json::from_slice::<Grants>(&bytes) {
        return Ok(map);
    }
    let old: BTreeMap<String, Grant> =
        serde_json::from_slice(&bytes).context("请检查本机目录授权记录")?;
    Ok(old
        .into_iter()
        .map(|(bot, grant)| {
            (
                bot,
                Folders {
                    active: Some(grant.scope.clone()),
                    folders: vec![grant],
                },
            )
        })
        .collect())
}

struct Store {
    base: PathBuf,
    workspace: PathBuf,
    current: RwLock<Grants>,
}

impl Store {
    fn persist(&self, next: Grants) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(&self.base)?;
        serde_json::to_writer(&mut file, &next)?;
        file.as_file().sync_all()?;
        file.persist(self.base.join("workspace-grants.json"))?;
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = next;
        Ok(())
    }

    fn update(&self, bot: &str, next: Folders) -> Result<()> {
        let mut map = self
            .current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if next.folders.is_empty() {
            map.remove(bot);
        } else {
            map.insert(bot.to_string(), next);
        }
        self.persist(map)
    }

    fn folders(&self, bot: &str) -> Folders {
        self.current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(bot)
            .cloned()
            .unwrap_or_default()
    }

    fn cleanup(&self, scope: &str) -> Result<()> {
        for dir in [
            self.workspace.join(scope),
            self.base.join("snapshots").join(scope),
        ] {
            match fs::remove_dir_all(dir) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e).context("请检查本机副本目录的清理权限"),
            }
        }
        Ok(())
    }

    fn expire(&self) -> Result<()> {
        let mut map = self
            .current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut changed = false;
        for folders in map.values_mut() {
            for grant in folders.folders.iter().filter(|g| g.temporary) {
                self.cleanup(&grant.scope)?;
                if folders.active.as_ref() == Some(&grant.scope) {
                    folders.active = None;
                }
                changed = true;
            }
            folders.folders.retain(|g| !g.temporary);
        }
        if changed {
            map.retain(|_, v| !v.folders.is_empty());
            self.persist(map)?;
        }
        Ok(())
    }
}

pub async fn end_session() {
    if let Some(store) = STORE.get()
        && let Ok(_write) = ACCESS.try_write()
    {
        let _ = store.expire();
    }
}

pub async fn initialize(config: &Config) -> Result<()> {
    let base = config.data_dir.canonicalize()?;
    let workspace = config.workspace_dir().canonicalize()?;
    ensure!(workspace == base.join("workspace"), "请检查本机工作区路径");
    let grants = load_grants(&base)?;
    let mut seen = std::collections::BTreeSet::new();
    for folders in grants.values() {
        ensure!(
            folders.active.is_none() || folders.selected().is_some(),
            "请检查已选工作目录"
        );
    }
    for grant in grants.values().flat_map(|f| &f.folders) {
        ensure!(
            grant
                .scope
                .strip_prefix(PREFIX)
                .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                && matches!(grant.access.as_str(), "read" | "write" | "direct")
                && seen.insert(&grant.scope)
                && grant.root.is_absolute(),
            "请检查本机目录授权记录"
        );
    }
    let store = Store {
        base,
        workspace,
        current: RwLock::new(grants),
    };
    store.expire()?;
    ensure!(STORE.set(store).is_ok(), "此工作区已打开");
    Ok(())
}

pub(crate) fn enabled() -> bool {
    STORE.get().is_some()
}

pub(crate) fn base_scope(user: &str, bot: &str) -> String {
    if let Some(store) = STORE.get()
        && user == "default"
    {
        let grants = store.current.read().unwrap_or_else(|e| e.into_inner());
        if let Some(grant) = grants.get(bot).and_then(Folders::selected) {
            return grant.scope.clone();
        }
        if !bot.is_empty() && bot != "default" {
            return format!("bot-{}", crate::auth::hash_token(bot));
        }
    }
    user.into()
}

pub(crate) fn managed(scope: &str) -> bool {
    enabled() && (scope.starts_with(PREFIX) || scope.starts_with("bot-"))
}

pub(crate) fn file_owner(scope: &str) -> Option<&'static str> {
    managed(scope).then_some("default")
}

pub(crate) fn access(scope: &str) -> Result<bool> {
    let Some(store) = STORE.get() else {
        return Ok(true);
    };
    let root = scope.split('/').next().unwrap_or_default();
    if !root.starts_with(PREFIX) {
        return Ok(true);
    }
    let grants = store.current.read().unwrap_or_else(|e| e.into_inner());
    let grant = grants
        .values()
        .filter_map(Folders::selected)
        .find(|g| g.scope == root)
        .context("项目授权已撤销")?;
    #[cfg(target_os = "macos")]
    directory::check_copy(&store.workspace, grant)?;
    Ok(grant.access != "read")
}

#[cfg(target_os = "macos")]
pub(crate) async fn direct(scope: &str, apply: bool) -> Result<bool> {
    let Some(store) = STORE.get() else {
        return Ok(false);
    };
    let root = scope.split('/').next().unwrap_or_default();
    if !root.starts_with(PREFIX) {
        return Ok(false);
    }
    let owner = store
        .current
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(_, f)| {
            f.selected()
                .is_some_and(|g| g.scope == root && g.access == "direct")
        })
        .map(|(bot, _)| bot.clone());
    let Some(bot) = owner else { return Ok(false) };
    let scope = root.to_string();
    tokio::task::spawn_blocking(move || {
        let mut folders = store.folders(&bot);
        let grant = folders
            .folders
            .iter_mut()
            .find(|g| g.scope == scope)
            .context("请重新选择文件夹")?;
        directory::check_copy(&store.workspace, grant)?;
        if apply {
            let saved = directory::save(store, grant);
            if saved.is_err() {
                grant.access = "write".into();
            }
            store.update(&bot, folders)?;
            saved.context("直接写入遇到冲突，已保留可修改副本并暂停直接写入")?;
        } else {
            directory::refresh(store, &bot, folders, &scope)?;
        }
        Ok(true)
    })
    .await?
}

async fn cancel(state: &AppState, bot: &str, scope: &str) -> Result<()> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let rows:Vec<(String,String)>=sqlx::query_as("UPDATE turns SET cancel_requested=1,status='cancelled',finished_at=? WHERE user_id='default' AND bot_id=? AND status IN ('queued','running','waiting_approval','paused') RETURNING id,conversation_id")
        .bind(db::now_iso()).bind(bot).fetch_all(&mut *tx).await?;
    for (id, _) in &rows {
        sqlx::query("UPDATE approvals SET status='cancelled' WHERE status='pending' AND turn_id=?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    let status = state
        .executor
        .resources(scope, "stop")
        .await
        .map_err(anyhow::Error::msg)?;
    ensure!(status["active"] == 0, "项目任务正在停止，请稍后重试");
    for (id, conversation) in rows {
        let ev = crate::events::record_event(
            &state.db,
            "turn.cancelled",
            Some(&conversation),
            Some(&id),
            None,
            json!({}),
        )
        .await?;
        state.bus.publish_event(ev);
    }
    Ok(())
}

pub async fn action(state: &AppState, frame: &Value) -> Result<Value> {
    let store = STORE.get().context("请打开本机工作区")?;
    let bot = frame["bot_id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("请选择助手")?;
    let kind = frame["action"].as_str().context("请选择项目操作")?;
    if kind == "status" {
        return Ok(store
            .current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(bot)
            .map_or(json!({"folders":[]}), Folders::status));
    }
    let _turns = TURN_CREATE_LOCK.lock().await;
    let target = frame["scope"].as_str();
    if kind == "revoke" {
        let current = store.folders(bot);
        let Some(scope) = target.or(current.active.as_deref()) else {
            return Ok(current.status());
        };
        ensure!(
            current.folders.iter().any(|g| g.scope == scope),
            "文件夹授权已变化，请重新打开"
        );
        if current.active.as_deref() == Some(scope) {
            cancel(state, bot, scope).await?;
        }
        let _write = tokio::time::timeout(std::time::Duration::from_secs(5), ACCESS.write())
            .await
            .context("任务正在停止，请稍后重试")?;
        let remaining = state
            .executor
            .resources(scope, "stop")
            .await
            .map_err(anyhow::Error::msg)?;
        ensure!(remaining["active"] == 0, "项目任务正在停止，请稍后重试");
        let mut next = store.folders(bot);
        next.folders.retain(|g| g.scope != scope);
        if next.active.as_deref() == Some(scope) {
            next.active = None;
        }
        let result = next.status();
        store.update(bot, next)?;
        store.cleanup(scope)?;
        return Ok(result);
    }
    ensure!(
        matches!(kind, "attach" | "save" | "select"),
        "请选择项目操作"
    );
    ensure!(sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM bots WHERE id=? AND user_id='default' AND archived_at IS NULL)").bind(bot).fetch_one(&state.db).await?,"请选择本机助手");
    ensure!(
        !sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM turns WHERE user_id='default' AND bot_id=? AND status IN ('queued','running','waiting_approval','paused'))")
            .bind(bot).fetch_one(&state.db).await?,
        "请先完成或停止此助手的任务"
    );
    let _write = ACCESS
        .try_write()
        .context("请等待当前工具完成后再操作项目")?;
    let scope = base_scope("default", bot);
    let status = state
        .executor
        .resources(&scope, "status")
        .await
        .map_err(anyhow::Error::msg)?;
    ensure!(status["active"] == 0, "请先停止项目中的后台进程");
    #[cfg(target_os = "macos")]
    {
        let frame = frame.clone();
        let bot = bot.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut next = store.folders(&bot);
            let mut saved = 0;
            let target = frame["scope"].as_str();
            match frame["action"].as_str() {
                Some("attach") => {
                    let grant = directory::attach(store, &frame, &next)?;
                    next.active = Some(grant.scope.clone());
                    next.folders.push(grant);
                }
                Some("select") => {
                    let scope = target.context("请选择工作目录")?;
                    if scope.is_empty() {
                        next.active = None;
                    } else {
                        let grant = next
                            .folders
                            .iter()
                            .find(|g| g.scope == scope)
                            .context("请重新选择文件夹")?;
                        directory::check_copy(&store.workspace, grant)?;
                        next.active = Some(scope.to_owned());
                    }
                }
                _ => {
                    let active = next.active.as_deref().context("请先选择项目目录")?;
                    ensure!(
                        target.is_none_or(|s| s == active),
                        "工作目录已切换，请重新确认"
                    );
                    let grant = next
                        .folders
                        .iter_mut()
                        .find(|g| g.scope == active)
                        .context("请重新选择文件夹")?;
                    ensure!(grant.access == "write", "仅可修改副本需要手动写回");
                    saved = match directory::save(store, grant) {
                        Ok(saved) => saved,
                        Err(error) => {
                            store.update(&bot, next)?;
                            return Err(error);
                        }
                    };
                }
            }
            let mut info = next.status();
            info["saved"] = json!(saved);
            store.update(&bot, next)?;
            Ok(info)
        })
        .await?
    }
    #[cfg(not(target_os = "macos"))]
    bail!("本机项目需要 macOS")
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
