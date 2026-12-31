use crate::{
    agent::{policy, runtime::turn_scope},
    auth::Device,
    db::{self, models::TurnRow, workbench as store},
    error::{ApiError, ApiResult},
    executor::workbench::{DevSnapshot, Operation},
    services::{audit, settings},
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, State},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::{DevSession, DevTree};
use ts_rs::TS;

#[derive(Serialize, TS)]
pub struct DevPanel {
    pub tree: Option<DevTree>,
    pub directory: String,
    pub workspace: DevSnapshot,
    pub can_write: bool,
    pub terminal: bool,
    pub preview: bool,
    pub cli: bool,
    pub check: bool,
    pub seconds: u64,
    pub recent: Vec<DevSession>,
    pub code_runs: Vec<DevSession>,
}
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DevAction {
    pub action: String,
    #[ts(optional)]
    pub revision: Option<String>,
    #[ts(optional)]
    pub path: Option<String>,
    #[ts(optional)]
    pub paths: Option<Vec<String>>,
    #[ts(optional)]
    pub text: Option<String>,
    #[ts(optional)]
    pub session_id: Option<String>,
    #[ts(optional)]
    pub confirm: Option<String>,
    #[ts(optional)]
    pub code_write: Option<bool>,
}
#[derive(Serialize, TS, Default)]
pub struct DevResult {
    pub content: Option<String>,
    pub commit: Option<String>,
    pub tree: Option<DevTree>,
    pub session: Option<DevSession>,
    pub port: Option<u16>,
    pub html: Option<String>,
}
struct Current {
    turn: TurnRow,
    tree: Option<DevTree>,
    scope: String,
    write: bool,
    process: bool,
    layers: settings::SettingsLayers,
}
fn missing() -> ApiError {
    ApiError::NotFound("请重新选择任务或终端会话。".into())
}
fn denied() -> ApiError {
    ApiError::Forbidden("请核对工作台和工具授权。".into())
}
fn seconds() -> u64 {
    std::env::var("DEV_SESSION_SECONDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(600)
        .clamp(5, 3600)
}
fn enabled(s: &AppState, u: &str, kind: &str) -> bool {
    let on = |k| s.config.permits(k, u);
    on("workbench")
        && match kind {
            "check" => on("workbench_write"),
            "terminal" => on("workbench_write") && on("dev_terminal"),
            "cli" => on("workbench_write") && on("dev_cli"),
            "codex" => on("workbench_write") && on("dev_cli") && on("dev_codex"),
            "preview" => on("dev_preview"),
            _ => false,
        }
}
async fn current(s: &AppState, u: &str, id: &str) -> ApiResult<Current> {
    let turn = db::turns::get_for_user(&s.db, id, u)
        .await?
        .ok_or_else(missing)?;
    let tree = store::tree(&s.db, u, id, &turn.conversation_id).await?;
    let scope = if let Some(t) = &tree {
        format!("{u}/{}", t.directory)
    } else {
        turn_scope(&turn)
    };
    let layers = settings::load_layers(&s.db, u, &turn.bot_id).await?;
    let allowed = |tool| {
        [&layers.user, &layers.merged]
            .iter()
            .all(|l| policy::tool_permitted(tool, &l.allowed_tools, &l.disabled_tools))
    };
    let write = s.config.permits("workbench_write", u)
        && s.config.permits("workbench", u)
        && layers
            .bot
            .as_ref()
            .is_some_and(|b| b.user_id == u && b.archived_at.is_none());
    let process = write && allowed("shell");
    Ok(Current {
        turn,
        tree,
        scope,
        write,
        process,
        layers,
    })
}
impl Current {
    fn operation(&self, action: &str) -> Operation {
        Operation {
            action: action.to_string(),
            scope: self.scope.clone(),
            base: self.tree.as_ref().map(|t| t.base.clone()),
            ..Default::default()
        }
    }
}
pub async fn panel(
    State(s): State<AppState>,
    Path(id): Path<String>,
    d: Device,
) -> ApiResult<Json<DevPanel>> {
    let u = &d.user_id;
    if !s.config.permits("workbench", u) {
        return Err(denied());
    }
    let c = current(&s, u, &id).await?;
    let mut workspace: DevSnapshot =
        serde_json::from_value(s.executor.workbench(&c.operation("inspect")).await?)
            .map_err(ApiError::internal)?;
    workspace.codex &= enabled(&s, u, "codex") && code_allowed(&c, false);
    workspace.code_write &= workspace.codex && code_allowed(&c, true);
    let code_runs = store::code_runs(&s.db, u, &c.turn.conversation_id, &c.scope).await?;
    let terminal = c.process && enabled(&s, u, "terminal");
    let cli = c.process && enabled(&s, u, "cli") && !workspace.cli_label.is_empty();
    let check = c.process && !workspace.check_label.is_empty();
    let preview = enabled(&s, u, "preview");
    let recent = store::recent(&s.db, u, &id).await?;
    Ok(Json(DevPanel {
        code_runs,
        tree: c.tree,
        directory: c.scope.strip_prefix(&format!("{u}/")).unwrap_or(".").into(),
        workspace,
        can_write: c.write,
        terminal,
        cli,
        preview,
        check,
        seconds: seconds(),
        recent,
    }))
}

fn code_allowed(c: &Current, writable: bool) -> bool {
    c.process
        && (!writable || c.tree.is_some())
        && [&c.layers.user, &c.layers.merged].iter().all(|l| {
            l.deny_commands.is_empty()
                && policy::tool_permitted("read_file", &l.allowed_tools, &l.disabled_tools)
                && (!writable
                    || policy::tool_permitted("write_file", &l.allowed_tools, &l.disabled_tools))
        })
}

fn receipt(row: &mut DevSession, value: &Value, guard: &crate::services::redact::Redactor) {
    row.status = value["status"].as_str().unwrap_or("expired").into();
    row.exit_code = value["exit_code"].as_i64().map(|v| v as i32);
    let log = |v: &Value| -> String {
        let text = guard.plain(v.as_str().unwrap_or_default());
        let start = text
            .char_indices()
            .rev()
            .nth(32_767)
            .map(|v| v.0)
            .unwrap_or(0);
        text[start..].to_owned()
    };
    if let Some(code) = row.code.as_mut() {
        let v = &value["codex"];
        if let Some(thread) = v["thread"]
            .as_str()
            .filter(|s| uuid::Uuid::parse_str(s).is_ok())
        {
            if code.thread.as_deref().is_some_and(|old| old != thread) {
                code.stage = "mismatch".into();
                row.stderr = "请核对这次会话的身份和配置。".into();
                return;
            }
            code.thread = Some(thread.to_string());
        }
        code.stage = v["stage"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("starting")
            .to_string();
        code.usage = v["usage"].as_i64();
        row.stdout = log(&v["answer"]);
        if code.writable
            && code.file.is_some()
            && row.status == "exited"
            && row.exit_code == Some(0)
            && code.stage == "completed"
            && code.thread.is_some()
        {
            if let Some(change) = v["answer"]
                .as_str()
                .and_then(|raw| serde_json::from_str::<store::CodeEdit>(raw).ok())
                .filter(|edit| {
                    !edit.summary.trim().is_empty()
                        && !edit.after.contains('\0')
                        && guard.plain(&edit.before) == edit.before
                        && guard.plain(&edit.after) == edit.after
                })
            {
                row.stdout = guard.plain(&change.summary);
                if change.before != change.after && !change.before.is_empty() {
                    code.edit = Some(change);
                }
            } else {
                row.stdout = "已收到回复，可选取更短的文件片段后重新生成修改建议。".into();
            }
        }
        row.stderr = guard.plain(
            &v["commands"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n"),
        );
        if row.status != "running" && row.exit_code != Some(0) && row.stderr.is_empty() {
            row.stderr = "请核对执行器上的 CLI 配置、登录状态与连接。".into();
        }
        return;
    }
    if value["stdout"].is_string() {
        row.stdout = log(&value["stdout"]);
    }
    if value["stderr"].is_string() {
        row.stderr = log(&value["stderr"]);
    }
}
async fn remember(s: &AppState, d: &Device, id: &str, action: &str, revision: &str, extra: Value) {
    let _ = audit::record(
        &s.db,
        Some(&d.id),
        &format!("workbench.{action}"),
        Some(id),
        json!({"revision":revision,"result":extra}),
    )
    .await;
}

async fn manage(s: &AppState, c: &Current, d: &Device, b: DevAction) -> ApiResult<DevResult> {
    let id = &c.turn.id;
    let u = &d.user_id;
    let key = b.session_id.as_deref().ok_or_else(missing)?;
    let mut row = store::session(&s.db, u, id, key)
        .await?
        .ok_or_else(missing)?;
    if row.status != "running" {
        return Ok(DevResult {
            session: Some(row),
            ..Default::default()
        });
    }
    let active = store::running_one(&s.db, u, id, &row.id)
        .await?
        .ok_or_else(missing)?;
    let permitted = enabled(s, u, &row.kind)
        && (row.kind == "preview" || c.process)
        && row
            .code
            .as_ref()
            .is_none_or(|code| code_allowed(c, code.writable))
        && active.scope == c.scope
        && row.expires_at > db::now_iso()
        && db::account_limits::connected(&s.db, u, &active.device_id).await;
    let mut op = c.operation(if permitted { &b.action } else { "stop" });
    op.scope = active.scope;
    op.kind = row.kind.clone();
    op.id = row.id.clone();
    if op.action == "input" {
        if active.device_id != d.id || !matches!(row.kind.as_str(), "terminal" | "cli") {
            return Err(denied());
        }
        op.text = b.text.unwrap_or_default();
        if op.text.is_empty() || op.text.len() > 8192 {
            return Err(ApiError::BadRequest("请发送 8 KB 以内的输入。".into()));
        }
        command_allowed(c, &op.text)?;
    }
    let guard = s.secrets.redactor(u).await.map_err(|_| denied())?;
    let value = s.executor.workbench(&op).await?;
    receipt(&mut row, &value, &guard);
    if row.status != "running" {
        store::finish(&s.db, u, &row).await?;
        remember(
            s,
            d,
            id,
            "finished",
            &row.revision,
            json!({"id":row.id,"kind":row.kind,"status":row.status,"exit":row.exit_code}),
        )
        .await;
    } else if op.action == "input" {
        remember(s, d, id, "input", &row.revision, json!({"id":row.id})).await;
    }
    Ok(DevResult {
        session: Some(row),
        html: value["html"].as_str().map(str::to_owned),
        port: value["port"].as_u64().and_then(|n| u16::try_from(n).ok()),
        ..Default::default()
    })
}
fn command_allowed(c: &Current, cmd: &str) -> ApiResult<()> {
    let args = json!({"command":cmd.trim()});
    if policy::hardline_violation("shell", &args).is_some()
        || [&c.layers.user, &c.layers.merged]
            .iter()
            .any(|l| policy::deny_list_violation("shell", &args, &l.deny_commands).is_some())
    {
        return Err(denied());
    }
    Ok(())
}

pub async fn action(
    State(s): State<AppState>,
    Path(id): Path<String>,
    d: Device,
    Json(b): Json<DevAction>,
) -> ApiResult<Json<DevResult>> {
    let u = &d.user_id;
    let c = current(&s, u, &id).await?;
    if matches!(b.action.as_str(), "status" | "input" | "stop") {
        return manage(&s, &c, &d, b).await.map(Json);
    }
    if !s.config.permits("workbench", u) {
        return Err(denied());
    }
    let action = &b.action;
    let mut op = c.operation(action);
    op.revision = b.revision.unwrap_or_default();
    if op.revision.len() != 64 {
        return Err(ApiError::Conflict("请刷新工作区后重试。".into()));
    }
    op.path = b.path.unwrap_or_default();
    op.paths = b.paths.unwrap_or_default();
    op.text = b.text.unwrap_or_default();
    let mut result = DevResult::default();
    if action == "read" {
        let value = s.executor.workbench(&op).await?;
        result.content = value["content"].as_str().map(str::to_owned);
        return Ok(Json(result));
    }
    if !c.write && action != "preview" {
        return Err(denied());
    }
    if matches!(action.as_str(), "commit" | "merge") && b.confirm.as_ref() != Some(&op.revision) {
        return Err(ApiError::Conflict("查看最新变更并确认版本后继续。".into()));
    }
    if !db::account_limits::connected(&s.db, u, &d.id).await {
        return Err(denied());
    }
    match action.as_str() {
        "codex_apply" => {
            if !enabled(&s, u, "codex") || !code_allowed(&c, true) {
                return Err(denied());
            }
            let target = b.session_id.as_deref().ok_or_else(missing)?;
            let runs = store::code_runs(&s.db, u, &c.turn.conversation_id, &c.scope).await?;
            let row = runs.iter().find(|r| r.id == target).ok_or_else(missing)?;
            let code = row
                .code
                .as_ref()
                .filter(|v| v.writable && v.stage == "completed" && v.thread.is_some())
                .ok_or_else(denied)?;
            if row.status != "exited"
                || row.exit_code != Some(0)
                || row.revision != op.revision
                || b.confirm.as_deref() != Some(&row.revision)
                || !op.path.is_empty()
                || !op.paths.is_empty()
                || !op.text.is_empty()
            {
                return Err(ApiError::Conflict(
                    "请在原工作树核对这份建议和当前版本。".into(),
                ));
            }
            op.path = code.file.clone().ok_or_else(missing)?;
            op.paths = vec![code.branch.clone()];
            op.text = serde_json::to_string(code.edit.as_ref().ok_or_else(missing)?)
                .map_err(ApiError::internal)?;
            s.executor.workbench(&op).await?;
            remember(
                &s,
                &d,
                &id,
                action,
                &op.revision,
                json!({"session_id":row.id}),
            )
            .await;
        }
        "save" | "commit" | "merge" => {
            if action == "merge" && c.tree.is_none() {
                return Err(denied());
            }
            let value = s.executor.workbench(&op).await?;
            result.commit = value["head"].as_str().map(str::to_string);
            remember(
                &s,
                &d,
                &id,
                action,
                &op.revision,
                json!({"commit":result.commit,"files":op.paths.len()}),
            )
            .await;
        }
        "fork" => {
            if let Some(t) = c.tree {
                return Ok(Json(DevResult {
                    tree: Some(t),
                    ..Default::default()
                }));
            }
            if c.scope != *u {
                return Err(denied());
            }
            let key = uuid::Uuid::new_v4().simple().to_string();
            op.path = format!("dev-{key}");
            let value = s.executor.workbench(&op).await?;
            let tree = DevTree {
                id: key,
                source_turn: Some(id.clone()),
                conversation_id: uuid::Uuid::new_v4().simple().to_string(),
                base: value["base"].as_str().ok_or_else(missing)?.into(),
                branch: value["branch"].as_str().ok_or_else(missing)?.into(),
                directory: format!(".worktrees/{}", op.path),
            };
            if let Err(e) = store::record_tree(&s.db, u, &c.turn.bot_id, &tree).await {
                let _ = s.executor.worktree_remove(u, &op.path).await;
                return Err(e);
            }
            remember(
                &s,
                &d,
                &id,
                "fork",
                &op.revision,
                json!({"tree":tree.id,"base":tree.base}),
            )
            .await;
            result.tree = Some(tree);
        }
        "terminal" | "cli" | "check" | "preview" | "codex" => {
            if !enabled(&s, u, action) || (action != "preview" && !c.process) {
                return Err(denied());
            }
            if action == "terminal" {
                command_allowed(&c, &op.text)?;
            }
            let mut title = String::new();
            if action == "codex" {
                op.code_write = b.code_write.unwrap_or(false);
                let can = code_allowed(&c, op.code_write);
                if !can || op.code_write && b.confirm.as_ref() != Some(&op.revision) {
                    return Err(denied());
                }
                title = s
                    .secrets
                    .redactor(u)
                    .await
                    .map_err(|_| denied())?
                    .plain(&op.text)
                    .lines()
                    .next()
                    .unwrap_or("Codex")
                    .chars()
                    .take(72)
                    .collect();
                if op.code_write && op.path.is_empty() {
                    return Err(ApiError::BadRequest("请选择工作树中的目标文件。".into()));
                }
                op.paths = if op.path.is_empty() {
                    vec![]
                } else {
                    vec![std::mem::take(&mut op.path)]
                };
                if let Some(previous) = b.session_id.as_ref() {
                    let runs =
                        store::code_runs(&s.db, u, &c.turn.conversation_id, &c.scope).await?;
                    let old = runs
                        .iter()
                        .find(|r| r.id == *previous)
                        .ok_or_else(missing)?;
                    let code = old
                        .code
                        .as_ref()
                        .filter(|v| {
                            v.writable == op.code_write
                                && v.stage != "mismatch"
                                && old.status != "running"
                        })
                        .ok_or_else(denied)?;
                    op.id = code.thread.clone().ok_or_else(missing)?;
                    op.path = code.branch.clone();
                    title = code.title.clone();
                }
            }
            op.kind = action.clone();
            op.seconds = seconds();
            if action != "preview" && action != "codex" {
                op.action = "start".into();
            }
            let value = s.executor.workbench(&op).await?;
            let row = DevSession {
                code: (action == "codex").then(|| store::CodeThread {
                    file: op.paths.first().cloned(),
                    edit: None,
                    turn: id.clone(),
                    thread: (!op.id.is_empty()).then(|| op.id.clone()),
                    title,
                    branch: value["branch"].as_str().unwrap_or_default().into(),
                    head: value["head"].as_str().unwrap_or_default().into(),
                    billing: value["billing"].as_str().unwrap_or_default().into(),
                    writable: op.code_write,
                    usage: None,
                    stage: "starting".into(),
                }),
                id: value["id"].as_str().ok_or_else(missing)?.into(),
                kind: op.kind.clone(),
                revision: op.revision.clone(),
                status: "running".into(),
                stdout: String::new(),
                stderr: String::new(),
                exit_code: None,
                created_at: db::now_iso(),
                expires_at: (chrono::Utc::now() + chrono::Duration::seconds(op.seconds as i64))
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            };
            if let Err(e) = store::insert(&s.db, u, &id, &op.scope, &d.id, &row).await {
                op.id = row.id;
                op.action = "stop".into();
                let _ = s.executor.workbench(&op).await;
                return Err(e);
            }
            remember(
                &s,
                &d,
                &id,
                action,
                &op.revision,
                json!({"id":row.id,"expires_at":row.expires_at}),
            )
            .await;
            result.session = Some(row);
        }
        _ => return Err(ApiError::BadRequest("请选择工作台操作。".into())),
    }
    Ok(Json(result))
}

pub async fn watch(s: AppState) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        for (id, scope, kind) in store::cleanup(&s.db).await.unwrap_or_default() {
            let op = Operation {
                action: "stop".into(),
                id: id.clone(),
                scope,
                kind,
                ..Default::default()
            };
            if s.executor.workbench(&op).await.is_ok() {
                let _ = store::cleared(&s.db, &id).await;
            }
        }
        for active in store::running(&s.db).await.unwrap_or_default() {
            let user = &active.user_id;
            let revoked = !enabled(&s, user, &active.kind)
                || active.expires_at < db::now_iso()
                || !db::account_limits::connected(&s.db, user, &active.device_id).await
                || current(&s, user, &active.turn_id).await.map_or(true, |c| {
                    c.scope != active.scope
                        || (active.kind != "preview" && !c.process)
                        || (active.kind == "codex" && !code_allowed(&c, active.writable))
                });
            if active.kind == "preview" && !revoked {
                continue;
            }
            let op = Operation {
                action: if revoked { "stop" } else { "status" }.into(),
                id: active.id.clone(),
                scope: active.scope,
                kind: active.kind,
                ..Default::default()
            };
            let Ok(value) = s.executor.workbench(&op).await else {
                continue;
            };
            if value["status"] == "running" {
                continue;
            }
            if let Ok(Some(mut row)) =
                store::session(&s.db, user, &active.turn_id, &active.id).await
                && row.status == "running"
            {
                let Ok(guard) = s.secrets.redactor(user).await else {
                    continue;
                };
                receipt(&mut row, &value, &guard);
                if revoked {
                    row.status = if row.expires_at < db::now_iso() {
                        "time_limit"
                    } else {
                        "revoked"
                    }
                    .to_string();
                }
                let _ = store::finish(&s.db, user, &row).await;
                let _ = audit::record(
                    &s.db,
                    Some(&active.device_id),
                    "workbench.finished",
                    Some(&active.turn_id),
                    json!({"id":row.id,"kind":row.kind,"status":row.status,"exit":row.exit_code}),
                )
                .await;
            }
        }
    }
}
