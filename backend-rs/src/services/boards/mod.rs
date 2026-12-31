mod dispatch;
pub(crate) mod evidence;
use crate::{
    auth::Device,
    db::{
        self,
        boards::{self as store, BoardRun, BoardSource, BoardSpec, BoardTask, TaskBoard},
        teams,
    },
    error::{ApiError, ApiResult},
    state::AppState,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

#[derive(Deserialize, Serialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct NewBoard {
    pub client_id: String,
    pub revision: i64,
    pub goal: String,
    pub budget: i64,
    pub parallel: usize,
    pub automatic: bool,
    pub tasks: Vec<BoardSpec>,
}
#[derive(Deserialize, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct BoardChange {
    pub revision: i64,
    pub action: String,
    pub key: Option<String>,
    pub reason: Option<String>,
    pub budget: Option<i64>,
    pub version: Option<String>,
}
fn bad(s: &str) -> ApiError {
    ApiError::BadRequest(s.into())
}
fn digest(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
fn writable(s: &AppState, u: &str) -> ApiResult<()> {
    if s.config.teams_for(u) && s.config.permits("team_boards", u) {
        Ok(())
    } else {
        Err(ApiError::Forbidden("任务板历史可供查阅".into()))
    }
}
fn unique(v: &[String]) -> bool {
    v.iter().collect::<HashSet<_>>().len() == v.len()
}
fn validate(input: &NewBoard) -> ApiResult<()> {
    if input.goal.trim().is_empty()
        || input.goal.chars().count() > 300
        || !(1..=16).contains(&input.tasks.len())
        || !(1..=4).contains(&input.parallel)
        || !(1..=2_000_000).contains(&input.budget)
        || !(1..=128).contains(&input.client_id.trim().len())
    {
        return Err(bad("请填写目标、1 至 16 项任务、预算和 1 至 4 个并发名额"));
    }
    let all: HashMap<_, _> = input.tasks.iter().map(|t| (&t.key, t)).collect();
    if all.len() != input.tasks.len() {
        return Err(bad("请为任务使用独立编号"));
    }
    let mut paths = HashSet::new();
    let reviewers: HashSet<_> = input
        .tasks
        .iter()
        .filter(|t| t.kind == "verify")
        .map(|t| &t.owner)
        .collect();
    for t in &input.tasks {
        if !(1..=40).contains(&t.key.len())
            || !t
                .key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            || t.goal.trim().is_empty()
            || t.goal.chars().count() > 2000
            || t.condition.trim().is_empty()
            || t.condition.chars().count() > 500
            || t.retries > 3
            || t.files.len() > 4
            || !unique(&t.files)
            || !unique(&t.depends)
            || !(1..=64_000).contains(&t.tokens)
            || t.depends.iter().any(|k| !all.contains_key(k))
        {
            return Err(bad("请核对任务编号、目标、依赖、验收条件和预算"));
        }
        match t.kind.as_str() {
            "read" if t.path.is_none() && t.rows.is_none() => {}
            "write" => {
                let p = t.path.as_deref().unwrap_or_default();
                if reviewers.contains(&t.owner) {
                    return Err(bad("请选择独立的只读审查成员"));
                }
                if p.is_empty()
                    || p.len() > 180
                    || p.contains(['/', '\\'])
                    || p.starts_with('.')
                    || p.contains(char::is_control)
                    || !(super::teams::text_file(p, 0))
                    || !paths.insert(p.trim().to_lowercase())
                {
                    return Err(bad("每位写入者使用独立的 TXT、MD、JSON 或 CSV 文件名"));
                }
                if t.rows.is_some() {
                    return Err(bad("行数条件请填写在审查任务中"));
                }
            }
            "verify" if t.depends.len() == 1 && t.path.is_none() && t.files.is_empty() => {
                let source = all[&t.depends[0]];
                let csv = source
                    .path
                    .as_deref()
                    .is_some_and(|p| p.to_ascii_lowercase().ends_with(".csv"));
                if source.kind != "write"
                    || source.owner == t.owner
                    || (csv && source.files.is_empty())
                    || t.rows.is_some_and(|n| !csv || !(1..=5000).contains(&n))
                {
                    return Err(bad(
                        "请选择另一位成员交付的文件。核对 CSV 时需要原件，目标行数可选 1 至 5000 行",
                    ));
                }
            }
            _ => return Err(bad("请选择只读分析、文件交付或独立核验")),
        }
    }
    for t in &input.tasks {
        if t.kind != "verify"
            && input.tasks.iter().any(|v| {
                v.kind == "verify"
                    && t.depends.contains(&v.depends[0])
                    && !t.depends.contains(&v.key)
            })
        {
            return Err(bad("请将对应的审查任务也选为前置条件"));
        }
        if t.kind == "verify"
            && input
                .tasks
                .iter()
                .any(|v| v.kind == "verify" && v.key != t.key && v.depends == t.depends)
        {
            return Err(bad("每份交付选择一位独立审查成员"));
        }
    }
    let mut ready = HashSet::new();
    while ready.len() < all.len() {
        let n = ready.len();
        for task in &input.tasks {
            if task.depends.iter().all(|k| ready.contains(k)) {
                ready.insert(&task.key);
            }
        }
        if ready.len() == n {
            return Err(bad("任务依赖形成循环，请调整前置任务"));
        }
    }
    Ok(())
}

pub async fn create(s: &AppState, d: &Device, tid: &str, input: NewBoard) -> ApiResult<TaskBoard> {
    create_in(s, d, tid, input, false).await
}

pub async fn delegate(
    s: &AppState,
    d: &Device,
    chat: &str,
    input: NewBoard,
) -> ApiResult<TaskBoard> {
    create_in(s, d, chat, input, true).await
}

async fn create_in(
    s: &AppState,
    d: &Device,
    source: &str,
    input: NewBoard,
    chat: bool,
) -> ApiResult<TaskBoard> {
    let u = &d.user_id;
    writable(s, u)?;
    validate(&input)?;
    let scope = if chat {
        format!("chat:{source}")
    } else {
        source.into()
    };
    let hash = digest(serde_json::to_vec(&(&scope, &input)).map_err(ApiError::internal)?);
    let mut tx = s.db.begin_with("BEGIN IMMEDIATE").await?;
    if let Some(old) = store::previous(&mut tx, u, &input.client_id, &hash).await? {
        return Ok(old);
    }
    if !db::devices::current_in(&mut tx, d).await? {
        return Err(store::changed());
    }
    let ephemeral;
    let tid = if chat {
        let mut owners: Vec<_> = input.tasks.iter().map(|t| t.owner.clone()).collect();
        owners.sort();
        owners.dedup();
        let (final_task, parts) = input.tasks.split_last().ok_or_else(store::changed)?;
        if owners.len() > 8
            || !(1..=7).contains(&parts.len())
            || final_task.key != "summary"
            || final_task.kind != "read"
            || !final_task.files.is_empty()
            || final_task.depends.len() != parts.len()
            || !parts.iter().all(|t| final_task.depends.contains(&t.key))
        {
            return Err(bad("请安排一至七项分工，由当前助手汇总全部成果"));
        }
        ephemeral = store::temporary_team(&mut tx, u, source, &owners).await?;
        &ephemeral
    } else {
        if source.starts_with("chat-") {
            return Err(store::missing());
        }
        source
    };
    let team = teams::owned(&mut tx, u, tid).await?;
    if chat
        && input
            .tasks
            .last()
            .is_none_or(|last| last.owner != team.coordinator_id)
    {
        return Err(bad("请由当前助手汇总结果"));
    }
    if team.revision != input.revision {
        return Err(store::changed());
    }
    let members = teams::members(&mut tx, u, tid).await?;
    let find = |id: &str| {
        members
            .iter()
            .find(|m| m.bot_id == id && m.available && m.enabled)
            .ok_or_else(|| bad("请从当前群成员选择负责人和协调者"))
    };
    let coord = find(&team.coordinator_id)?;
    let mut tasks = vec![];
    for spec in input.tasks {
        let owner = find(&spec.owner)?;
        if (!spec.files.is_empty() || spec.kind == "verify" || !spec.depends.is_empty())
            && (!team.allow_files || !owner.allow_files)
        {
            return Err(ApiError::Forbidden(
                "请在群设置中开启对应成员的资料阅读权限".into(),
            ));
        }
        let mut sources = vec![];
        for file in &spec.files {
            let row = store::source(&mut tx, u, file).await?;
            if !super::teams::text_file(&row.name, row.size) {
                return Err(bad("请选择 128 KB 以内的文本资料"));
            }
            sources.push(BoardSource {
                id: row.id,
                name: row.name,
                sha256: row.sha256,
            });
        }
        tasks.push(BoardTask {
            owner_name: owner.display_name.clone(),
            role: owner.role.clone(),
            state: "queued".into(),
            reason: String::new(),
            feedback: String::new(),
            approved_by: None,
            runs: vec![],
            spec,
            sources,
        });
    }
    let mut board = TaskBoard {
        id: id(),
        team_id: tid.to_owned(),
        goal: input.goal,
        coordinator: team.coordinator_id.clone(),
        coordinator_name: coord.display_name.clone(),
        revision: 1,
        state: "active".into(),
        budget: input.budget,
        parallel: if s.config.permits("board_parallel", u) {
            input.parallel
        } else {
            1
        },
        automatic: input.automatic && s.config.permits("board_rework", u),
        tasks,
        updated_at: db::now_iso(),
        confirmed_by: None,
    };
    advance(&mut board);
    store::insert(&mut tx, u, &input.client_id, &hash, &board).await?;
    if chat {
        store::publish(&mut tx, source, &board, None).await?;
    }
    log(&mut tx, d, &board, "create", None).await?;
    tx.commit().await?;
    dispatch::kick(s, u);
    Ok(board)
}

async fn log(
    conn: &mut sqlx::SqliteConnection,
    d: &Device,
    b: &TaskBoard,
    action: &str,
    key: Option<&str>,
) -> ApiResult<()> {
    super::audit::record_scoped(
        conn,
        Some(&d.id),
        Some(&d.user_id),
        None,
        "team.board",
        Some(&b.id),
        serde_json::json!({"action":action,"key":key,"revision":b.revision,"state":b.state}),
    )
    .await?;
    Ok(())
}
fn last(t: &BoardTask) -> ApiResult<&BoardRun> {
    t.runs.last().ok_or_else(store::changed)
}
fn running(b: &TaskBoard) -> usize {
    b.tasks.iter().filter(|t| t.state == "running").count()
}
fn used(b: &TaskBoard) -> i64 {
    b.tasks
        .iter()
        .map(|t| {
            t.runs
                .iter()
                .map(|r| {
                    if matches!(r.state.as_str(), "running" | "interrupted" | "cancelled") {
                        r.tokens.max(t.spec.tokens)
                    } else {
                        r.tokens
                    }
                })
                .sum::<i64>()
        })
        .sum()
}
fn advance(b: &mut TaskBoard) {
    if b.state == "passed" || b.state == "cancelled" {
        return;
    }
    if b.state == "stopping" {
        if running(b) == 0 {
            b.state = "cancelled".into();
        }
        return;
    }
    let complete: HashSet<_> = b
        .tasks
        .iter()
        .filter(|t| t.state == "review")
        .map(|t| t.spec.key.clone())
        .collect();
    for task in &mut b.tasks {
        if !matches!(task.state.as_str(), "queued" | "approval" | "blocked") {
            continue;
        }
        let waiting: Vec<_> = task
            .spec
            .depends
            .iter()
            .filter(|k| !complete.contains(*k))
            .cloned()
            .collect();
        task.reason = String::new();
        task.state = if !waiting.is_empty() {
            task.reason = format!("等待 {}", waiting.join("、"));
            "blocked"
        } else if task.spec.kind == "write" && task.approved_by.is_none() {
            "approval"
        } else {
            "queued"
        }
        .into();
    }
    b.state = if complete.len() == b.tasks.len() {
        "review"
    } else if b
        .tasks
        .iter()
        .any(|t| matches!(t.state.as_str(), "running" | "queued" | "approval"))
    {
        "active"
    } else {
        "paused"
    }
    .into();
}
fn invalidate(b: &mut TaskBoard, key: &str, reason: &str, auto: bool) -> ApiResult<()> {
    let target = b
        .tasks
        .iter()
        .find(|t| t.spec.key == key)
        .ok_or_else(store::changed)?;
    if target.runs.len() > target.spec.retries {
        return Err(bad("已达到重试上限，可从新任务继续"));
    }
    let mut keys = HashSet::from([key.to_string()]);
    loop {
        let n = keys.len();
        for task in &b.tasks {
            if task.spec.depends.iter().any(|d| keys.contains(d)) {
                keys.insert(task.spec.key.clone());
            }
        }
        if n == keys.len() {
            break;
        }
    }
    if b.tasks.iter().any(|t| {
        keys.contains(&t.spec.key) && (t.state == "running" || t.runs.len() > t.spec.retries)
    }) {
        return Err(bad("请核对下游任务的运行状态和重试额度"));
    }
    for task in &mut b.tasks {
        if keys.contains(&task.spec.key) {
            task.state = "queued".into();
            if !auto || task.spec.key != key {
                task.approved_by = None;
            }
            task.reason = reason.into();
            if let Some(r) = task.runs.last_mut() {
                if r.state == "completed" {
                    r.state = "superseded".into();
                }
            }
        }
    }
    Ok(())
}
pub async fn change(s: &AppState, d: &Device, id: &str, c: BoardChange) -> ApiResult<TaskBoard> {
    let user = &d.user_id;
    if !matches!(c.action.as_str(), "cancel") {
        writable(s, user)?;
    }
    let mut tx = s.db.begin_with("BEGIN IMMEDIATE").await?;
    let mut b = store::get(&mut tx, user, id).await?;
    if !db::devices::current_in(&mut tx, d).await? {
        return Err(ApiError::Forbidden("请重新登录后查看任务板".into()));
    }
    if c.revision != b.revision || matches!(b.state.as_str(), "stopping" | "cancelled") {
        return Err(store::changed());
    }
    let key = c.key.as_deref().unwrap_or_default();
    let required = match c.action.as_str() {
        "approve" => Some(("board_approval", Some(key))),
        "resume" => Some(("board_resume", Some(key))),
        "budget" => Some(("board_budget", None)),
        "accept" => Some(("board_review", None)),
        _ => None,
    };
    if let Some((kind, item)) = required {
        store::require_decision(&mut tx, user, id, kind, item).await?;
    }
    let pos = b.tasks.iter().position(|t| t.spec.key == key);
    let index = || pos.ok_or_else(store::missing);
    match c.action.as_str() {
        "remember" if b.state == "passed" => {
            let task = &b.tasks[index()?];
            let run = last(task)?;
            if c.version.as_deref() != Some(&run.id) {
                return Err(store::changed());
            }
            store::keep(&mut tx, user, &b, run).await?;
        }
        _ if b.state == "passed" => return Err(store::changed()),
        "resume" => {
            let t = &mut b.tasks[index()?];
            if t.state != "held" {
                return Err(store::changed());
            }
            t.state = "queued".into();
        }
        "approve" => {
            let t = &mut b.tasks[index()?];
            if t.state != "approval" {
                return Err(store::changed());
            }
            t.approved_by = Some(d.id.clone());
        }
        "cancel" => {
            b.state = "stopping".into();
            for task in &mut b.tasks {
                if !matches!(
                    task.state.as_str(),
                    "running" | "review" | "failed" | "changes"
                ) {
                    task.state = "cancelled".into();
                }
            }
        }
        "budget" => {
            let budget = c
                .budget
                .filter(|v| *v > b.budget && *v <= 2_000_000)
                .ok_or_else(|| bad("请填写更高的总预算，最多 200 万 tokens"))?;
            b.budget = budget;
            for t in &mut b.tasks {
                if t.state == "budget" {
                    t.state = "queued".into();
                }
            }
        }
        "revise" if b.team_id.starts_with("chat-") => {
            let k = index()?;
            let reason = c.reason.as_deref().unwrap_or_default().trim();
            if reason.is_empty() || reason.chars().count() > 500 {
                return Err(bad("请填写本次要求，最多 500 字"));
            }
            let mut affected = HashSet::from([key.to_string()]);
            loop {
                let n = affected.len();
                for task in &b.tasks {
                    if task.spec.depends.iter().any(|dep| affected.contains(dep)) {
                        affected.insert(task.spec.key.clone());
                    }
                }
                if affected.len() == n {
                    break;
                }
            }
            for task in &mut b.tasks {
                if affected.contains(&task.spec.key) && task.state == "running" {
                    let r = task.runs.last_mut().ok_or_else(store::changed)?;
                    r.state = "interrupted".into();
                    r.finished = Some(db::now_iso());
                    r.estimated = true;
                    r.tokens = task.spec.tokens;
                    r.summary = "已按新要求调整，原请求用量按预留额度估算".into();
                    store::finish(&mut tx, user, r, None).await?;
                    task.state = "changes".into();
                }
            }
            invalidate(&mut b, key, reason, false)?;
            b.tasks[k].feedback = reason.to_owned();
        }
        "retry" => {
            let k = index()?;
            let t = &b.tasks[k];
            if !matches!(t.state.as_str(), "failed" | "changes" | "review") {
                return Err(store::changed());
            }
            let reason = c.reason.as_deref().unwrap_or_default().trim();
            if reason.is_empty() || reason.chars().count() > 500 {
                return Err(bad("请填写本次修改要求，最多 500 字"));
            }
            invalidate(&mut b, key, reason, false)?;
            b.tasks[k].feedback = reason.to_owned();
        }
        "accept" if b.state == "review" => {
            if c.version.as_deref()
                != Some(
                    last(b.tasks.last().ok_or_else(store::missing)?)?
                        .id
                        .as_str(),
                )
            {
                return Err(store::changed());
            }
            evidence::check_delivery(&mut tx, s, user, &b).await?;
            for t in &mut b.tasks {
                t.state = "passed".into();
            }
            b.state = "passed".into();
            b.confirmed_by = Some(d.id.clone());
        }
        _ => return Err(store::changed()),
    }
    advance(&mut b);
    store::save(&mut tx, user, &mut b).await?;
    log(&mut tx, d, &b, &c.action, c.key.as_deref()).await?;
    tx.commit().await?;
    dispatch::kick(s, user);
    Ok(b)
}
pub async fn download(
    s: &AppState,
    user: &str,
    id: &str,
    rid: &str,
) -> ApiResult<(String, Vec<u8>)> {
    let (name, bytes, sha) = store::file(&mut *s.db.acquire().await?, user, id, rid).await?;
    if sha != digest(&bytes) {
        return Err(store::changed());
    }
    Ok((name, bytes))
}
