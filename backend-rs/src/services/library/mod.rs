mod templates;
pub(crate) use templates::catalog;
use crate::{
    agent::{policy::tool_permitted, tools::ToolCallContext},
    auth::Device,
    config::Config,
    db::{
        self,
        library::{self as store, SkillInstallation, SkillManifest, SkillRun},
    },
    error::{ApiError, ApiResult},
    services::{
        audit,
        settings::{self, SettingsLayers},
    },
    state::AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use ts_rs::TS;
fn bad(s: &str) -> ApiError {
    ApiError::BadRequest(s.into())
}
fn digest(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn uuid() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
fn permitted(c: &Config, u: &str) -> ApiResult<()> {
    if c.permits("skill_versions", u) {
        Ok(())
    } else {
        Err(ApiError::Forbidden("请联系管理员开启技能版本".into()))
    }
}
fn missing(m: &SkillManifest, layers: &SettingsLayers) -> Vec<String> {
    m.tools
        .iter()
        .filter(|name| {
            [&layers.user, &layers.merged]
                .iter()
                .any(|l| !tool_permitted(name, &l.allowed_tools, &l.disabled_tools))
        })
        .cloned()
        .collect()
}
#[derive(Serialize, TS)]
pub struct SkillLibrary {
    pub templates: Vec<SkillManifest>,
    pub entries: Vec<SkillInstallation>,
    pub enabled: bool,
}
#[derive(Serialize, TS)]
pub struct SkillOutput {
    pub name: String,
    pub body: String,
    pub result: String,
    pub digest: String,
}
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SkillDraft {
    pub bot_id: String,
    pub kind: String,
    pub save: bool,
    pub target: Option<usize>,
    pub turn_id: Option<String>,
    pub board_id: Option<String>,
}
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SkillChange {
    pub revision: i64,
    pub action: String,
    pub version: i64,
    pub save: Option<bool>,
    pub target: Option<usize>,
    pub grant: Option<Vec<String>>,
}
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SkillInputs {
    pub version: i64,
    pub files: Vec<String>,
}

pub async fn list(s: &AppState, u: &str) -> ApiResult<SkillLibrary> {
    let enabled = s.config.permits("skill_versions", u);
    let mut tx = s.db.begin().await?;
    let mut entries = vec![];
    for id in store::ids(&mut tx, u).await? {
        entries.push(store::get(&mut tx, u, &id).await?)
    }
    tx.commit().await?;
    if entries.is_empty() && !enabled {
        permitted(&s.config, u)?
    }
    let mut policies = std::collections::HashMap::new();
    for e in &mut entries {
        if !policies.contains_key(&e.bot_id) {
            policies.insert(
                e.bot_id.clone(),
                settings::load_layers(&s.db, u, &e.bot_id).await?,
            );
        }
        let layers = &policies[&e.bot_id];
        for release in &mut e.versions {
            let m = &mut release.manifest;
            if m.accept.is_empty()
                && let Ok(spec) = templates::recipe(&m.kind)
            {
                m.multiple = spec.multiple();
                m.accept = spec.accept;
                m.output = spec.output;
            }
            release.missing = missing(&release.manifest, layers);
            if layers
                .bot
                .as_ref()
                .is_none_or(|b| b.archived_at.is_some() || b.user_id != u)
            {
                release.missing.push("Bot".into());
            }
        }
    }
    let templates = if enabled {
        templates::catalog()?
    } else {
        vec![]
    };
    Ok(SkillLibrary {
        templates,
        entries,
        enabled,
    })
}
async fn source(s: &AppState, u: &str, draft: &SkillDraft) -> ApiResult<(String, Option<usize>)> {
    let mut target = draft.target;
    let origin = match (&draft.turn_id, &draft.board_id) {
        (Some(tid), None) => {
            let r = super::review::page(s, u, tid).await?;
            if r.decision.as_deref() != Some("accepted") {
                return Err(ApiError::Conflict("请先确认任务交付".into()));
            }
            let csv = r
                .files
                .iter()
                .any(|f| f.path.to_ascii_lowercase().ends_with(".csv"));
            let format = if csv {
                "CSV"
            } else if r
                .files
                .iter()
                .any(|f| f.path.to_ascii_lowercase().ends_with(".md"))
            {
                "Markdown"
            } else {
                "文件"
            };
            format!(
                "已验收任务 · {format}交付 {} 项 · {} 次检查",
                r.files.len(),
                r.checks.len()
            )
        }
        (None, Some(bid)) => {
            let b = db::boards::get(&mut *s.db.acquire().await?, u, bid).await?;
            if b.state != "passed" || b.confirmed_by.is_none() {
                return Err(ApiError::Conflict("请先确认任务板交付".into()));
            }
            if templates::recipe(&draft.kind)?.multiple() {
                target = target.or_else(|| {
                    b.tasks.iter().find_map(|t| {
                        if t.spec.kind == "verify" {
                            t.spec.rows
                        } else {
                            None
                        }
                    })
                });
            }
            format!(
                "已验收任务板 · {} 步 · {} 项独立核验",
                b.tasks.len(),
                b.tasks.iter().filter(|t| t.spec.kind == "verify").count()
            )
        }
        (None, None) => "可信目录".into(),
        _ => return Err(bad("请选择一个来源")),
    };
    Ok((origin, target))
}
pub async fn create(s: &AppState, d: &Device, input: SkillDraft) -> ApiResult<SkillInstallation> {
    let u = &d.user_id;
    permitted(&s.config, u)?;
    let (origin, target) = source(s, u, &input).await?;
    let m = templates::compile(&input.kind, input.save, target, origin, 1)?;
    let id = uuid();
    let mut tx = s.db.begin_with("BEGIN IMMEDIATE").await?;
    store::create(&mut tx, u, &input.bot_id, &id).await?;
    store::add(&mut tx, &id, 1, &m).await?;
    audit::record_scoped(
        &mut *tx,
        Some(&d.id),
        Some(u),
        Some(&input.bot_id),
        "library.draft",
        Some(&id),
        json!({"kind":m.kind}),
    )
    .await?;
    let item = store::get(&mut tx, u, &id).await?;
    tx.commit().await?;
    Ok(item)
}
pub async fn change(
    s: &AppState,
    d: &Device,
    id: &str,
    input: SkillChange,
) -> ApiResult<SkillInstallation> {
    let u = &d.user_id;
    if input.action != "disable" {
        permitted(&s.config, u)?;
    }
    let mut item = store::get(&mut *s.db.acquire().await?, u, id).await?;
    if input.revision != item.revision {
        return Err(store::stale());
    }
    let release = item
        .versions
        .iter()
        .find(|r| r.version == input.version)
        .ok_or_else(store::stale)?;
    let m = &release.manifest;
    let mut add = None;
    let mut tested = None;
    let mut repair = None;
    if input.action != "disable" {
        db::bots::bot_for_user(&s.db, &item.bot_id, u)
            .await?
            .ok_or_else(store::missing)?;
        if matches!(input.action.as_str(), "test" | "activate") {
            let l = settings::load_layers(&s.db, u, &item.bot_id).await?;
            if !missing(m, &l).is_empty() {
                return Err(ApiError::Forbidden(
                    "请在 Bot 设置中启用所列工具后再试".into(),
                ));
            }
        }
    }
    match input.action.as_str() {
        "repair" => {
            let l = settings::load_layers(&s.db, u, &item.bot_id).await?;
            let names = missing(m, &l);
            if names.is_empty()
                || input.grant.as_ref() != Some(&names)
                || names.iter().any(|name| {
                    !tool_permitted(name, &l.user.allowed_tools, &l.user.disabled_tools)
                })
            {
                return Err(ApiError::Forbidden("更新账号的工具权限后刷新技能。".into()));
            }
            let bot = l
                .bot
                .filter(|b| b.user_id == *u)
                .ok_or_else(store::missing)?;
            let mut obj = l.bot_json;
            let mut allowed = l.merged.allowed_tools;
            let mut disabled = l.merged.disabled_tools;
            disabled.retain(|name| !names.contains(name));
            for name in &names {
                if !allowed.is_empty() && !allowed.contains(name) {
                    allowed.push(name.clone());
                }
                if !tool_permitted(name, &allowed, &disabled) {
                    return Err(ApiError::Forbidden("请核对 Bot 的工具分组规则".into()));
                }
            }
            if obj.contains_key("allowed_tools") {
                obj.insert("allowed_tools".into(), json!(allowed));
            }
            if obj.contains_key("disabled_tools") {
                obj.insert("disabled_tools".into(), json!(disabled));
            }
            repair = Some((bot, Value::Object(obj).to_string(), names));
        }
        "update" => {
            let v = item.versions.len() as i64 + 1;
            let save = input.save.unwrap_or(m.save);
            if m.save == save && m.target == input.target {
                return Err(bad("请调整交付方式或核验行数"));
            }
            add = Some((
                v,
                templates::compile(&m.kind, save, input.target, m.origin.clone(), v)?,
            ));
        }
        "test" => {
            let manifest = m.clone();
            tested = Some(
                tokio::task::spawn_blocking(move || templates::trial(&manifest))
                    .await
                    .map_err(ApiError::internal)??,
            );
        }
        "activate" => {
            if release.tested_at.is_none() {
                return Err(ApiError::Conflict("请先在干净目录试跑这一版".into()));
            }
            let mut allowed = input.grant.unwrap_or_default();
            allowed.sort();
            let mut expected = m.tools.clone();
            expected.sort();
            if allowed != expected {
                return Err(ApiError::Forbidden("请核对并确认这一版的工具权限".into()));
            }
            item.pinned = Some(release.version);
            item.enabled = true;
        }
        "disable" => item.enabled = false,
        _ => return Err(bad("请选择试跑、启用、更新或停用")),
    }
    let mut tx = s.db.begin_with("BEGIN IMMEDIATE").await?;
    store::save(&mut tx, u, &item).await?;
    if let Some((bot, serialized, names)) = repair {
        store::amend_tools(&mut tx, &bot, &serialized).await?;
        audit::record_scoped(
            &mut *tx,
            Some(&d.id),
            Some(u),
            Some(&item.bot_id),
            "bot.tools_granted",
            Some(id),
            json!({"tools":names}),
        )
        .await?;
    }
    if let Some((v, doc)) = add {
        store::add(&mut tx, id, v, &doc).await?;
    }
    if let Some(msg) = tested {
        store::tested(&mut tx, id, input.version, &msg).await?;
    }
    audit::record_scoped(
        &mut *tx,
        Some(&d.id),
        Some(u),
        Some(&item.bot_id),
        "library.change",
        Some(id),
        json!({"action":input.action,"version":input.version,"pin":item.pinned}),
    )
    .await?;
    let next = store::get(&mut tx, u, id).await?;
    tx.commit().await?;
    Ok(next)
}
pub async fn run(s: &AppState, d: &Device, id: &str, input: SkillInputs) -> ApiResult<SkillOutput> {
    let u = &d.user_id;
    permitted(&s.config, u)?;
    let item = store::get(&mut *s.db.acquire().await?, u, id).await?;
    if !item.enabled || item.pinned != Some(input.version) {
        return Err(store::stale());
    }
    let release = item
        .versions
        .into_iter()
        .find(|r| r.version == input.version && r.tested_at.is_some())
        .ok_or_else(store::stale)?;
    let m = release.manifest;
    let layers = settings::load_layers(&s.db, u, &item.bot_id).await?;
    if !missing(&m, &layers).is_empty() {
        return Err(ApiError::Forbidden("请核对技能的工具权限".into()));
    }
    if input.files.is_empty() || input.files.len() > 8 {
        return Err(bad("请选择 1 至 8 份输入文件"));
    }
    let mut files = vec![];
    let mut total = 0;
    let spec = templates::recipe(&m.kind)?;
    for fid in input.files {
        let row = db::files::find_for_user(&s.db, &fid, u)
            .await?
            .ok_or_else(store::missing)?;
        total += row.size;
        if !(1..=1024 * 1024).contains(&total) || !row.name.to_lowercase().ends_with(&spec.accept) {
            return Err(bad("请核对模板文件格式，输入合计至多 1 MB"));
        }
        let path = super::review::attachment_path(s, u, &row).await?;
        let bytes = tokio::fs::read(path).await.map_err(|_| store::missing())?;
        if bytes.len() as i64 != row.size || digest(&bytes) != row.sha256 || bytes.contains(&0) {
            return Err(store::stale());
        }
        files.push(String::from_utf8(bytes).map_err(|_| bad("请使用 UTF-8 文本"))?);
    }
    let out = tokio::task::spawn_blocking(move || templates::run(&m, &files))
        .await
        .map_err(ApiError::internal)??;
    store::record(
        &s.db,
        u,
        &item.bot_id,
        id,
        &SkillRun {
            id: uuid(),
            turn_id: None,
            version: input.version,
            name: out.name.clone(),
            digest: out.digest.clone(),
            used_at: db::now_iso(),
        },
    )
    .await?;
    Ok(out)
}
fn key(id: &str, m: &SkillManifest) -> String {
    format!("library/{}-{id}", m.name)
}
pub(crate) async fn index(
    pool: &SqlitePool,
    config: &Config,
    u: &str,
    b: &str,
) -> ApiResult<Vec<(String, String)>> {
    if !config.permits("skill_versions", u) {
        return Ok(vec![]);
    }
    let items = store::active(pool, u, b).await?;
    if items.is_empty() {
        return Ok(vec![]);
    }
    let l = settings::load_layers(pool, u, b).await?;
    Ok(items
        .into_iter()
        .filter(|(_, _, m)| missing(m, &l).is_empty())
        .map(|(id, v, m)| {
            (
                key(&id, &m),
                format!("{} (v{v}, {})", m.description, m.check),
            )
        })
        .collect())
}
pub(crate) async fn view(
    pool: &SqlitePool,
    config: &Config,
    ctx: &ToolCallContext,
    name: &str,
) -> ApiResult<Value> {
    let u = &ctx.user_id;
    let b = &ctx.bot_id;
    permitted(config, u)?;
    let (id, version, m) = store::active(pool, u, b)
        .await?
        .into_iter()
        .find(|(id, _, m)| key(id, m) == name)
        .ok_or_else(store::missing)?;
    if !missing(&m, &settings::load_layers(pool, u, b).await?).is_empty() {
        return Err(store::missing());
    }
    store::record(
        pool,
        u,
        b,
        &id,
        &SkillRun {
            id: uuid(),
            version,
            turn_id: Some(ctx.turn_id.clone()),
            name: m.name.clone(),
            digest: m.digest.clone(),
            used_at: db::now_iso(),
        },
    )
    .await?;
    super::skills::record_usage(pool, u, name).await?;
    Ok(json!({"name":name,"description":m.description,"version":version,"content":m.content}))
}
