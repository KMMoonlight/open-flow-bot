use anyhow::Result;
use std::collections::HashMap;

use super::{TurnProgress, lifecycle::ToolExecution, planning::read_tool};
use crate::{
    agent::{runtime::AgentRuntime, types::ToolCall},
    db::{models::TurnRow, now_iso},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::types::Json;

pub(crate) enum ExecEnd {
    Continue,
    Aborted,
}

#[derive(sqlx::FromRow)]
struct Run {
    request_id: String,
    call_json: Json<ToolCall>,
    read_only: bool,
    blocked: Option<String>,
    status: String,
    result: Option<String>,
    duration_ms: i64,
    evidence: Option<String>,
    file_version: Option<String>,
    attempts: i64,
}

pub(crate) fn target(call: &ToolCall) -> String {
    let args = &call.arguments;
    let mut label = vec![call.name.as_str()];
    for key in [
        "action", "command", "cwd", "path", "from", "to", "job_id", "id", "name", "ref",
    ] {
        if let Some(value) = args[key].as_str() {
            label.push(value);
        }
    }
    let label = label.join(" · ");
    if label.chars().count() > 240 {
        format!(
            "{}… · {:.16}",
            label.chars().take(220).collect::<String>(),
            format!("{:x}", Sha256::digest(&label))
        )
    } else {
        label
    }
}

pub(crate) fn receipt(call: &ToolCall, result: &str) -> (bool, Option<String>) {
    let v = serde_json::from_str::<Value>(result).unwrap_or_default();
    let exit = v["exit_code"].as_i64();
    let failed = !v["error"].is_null()
        || (call.name == "subagent"
            && (matches!(
                v["status"].as_str(),
                Some("failed" | "interrupted" | "cancelled")
            ) || v["results"].as_array().is_some_and(|list| {
                list.iter().any(|r| {
                    !r["error"].is_null()
                        || matches!(
                            r["status"].as_str(),
                            Some("failed" | "interrupted" | "cancelled")
                        )
                })
            })))
        || v["timed_out"] == true
        || v["success"] == false
        || exit.is_some_and(|n| n != 0);
    let evidence = if matches!(call.name.as_str(), "shell" | "process" | "execute_code")
        && let Some(code) = exit
    {
        Some(format!("{} · 退出码 {code}", target(call)))
    } else if failed {
        None
    } else if call.name == "write_file"
        && let Some(content) = call.arguments["content"].as_str()
        && v["bytes"].as_u64() == Some(content.len() as u64)
    {
        Some(format!(
            "{} · SHA-256 {:x}",
            target(call),
            Sha256::digest(content)
        ))
    } else {
        v["receipt_id"]
            .as_str()
            .or(v["request_id"].as_str())
            .or(v["version"].as_str())
            .map(|id| {
                format!(
                    "{} · {}",
                    target(call),
                    id.chars().take(120).collect::<String>()
                )
            })
    };
    (failed, evidence)
}

pub(crate) fn independent(call: &ToolCall) -> bool {
    read_tool(&call.name)
        || call.name == "read_tool_result"
        || (call.name == "shell"
            && call.arguments["command"].as_str().is_some_and(|cmd| {
                cmd.strip_prefix("echo ").is_some_and(|text| {
                    text.bytes().all(|c| {
                        c.is_ascii_alphanumeric() || matches!(c, b' ' | b'-' | b'_' | b'.')
                    })
                })
            }))
}

pub(crate) fn uncertain(result: &str) -> bool {
    let error = result.to_lowercase();
    [
        "executor returned invalid json",
        "executor is unreachable",
        "timeout",
        "timed out",
        "connection reset",
        "connection closed",
        "error sending request",
        "unexpected eof",
        "broken pipe",
        "超时",
        "断开连接",
        "response body",
        "invalid response",
        "502 bad gateway",
        "504 gateway",
    ]
    .iter()
    .any(|needle| error.contains(needle))
}

impl AgentRuntime {
    pub(super) async fn interrupt_at(
        &self,
        turn: &TurnRow,
        progress: &TurnProgress,
        reason: &str,
    ) -> Result<()> {
        if turn.origin != "interactive" {
            return self.fail(turn, reason).await;
        }
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        if !crate::db::turns::save_checkpoint(&mut *tx, &turn.id, &serde_json::to_string(progress)?)
            .await?
        {
            return Ok(());
        }
        sqlx::query("UPDATE turns SET status='interrupted',error=?,finished_at=?,pause_requested=0 WHERE id=? AND status='running'")
            .bind(reason).bind(now_iso()).bind(&turn.id).execute(&mut *tx).await?;
        tx.commit().await?;
        self.emit(
            turn,
            "turn.interrupted",
            json!({"status":"interrupted","error":reason}),
        )
        .await
    }

    pub(super) async fn execute_calls(
        &self,
        turn: &TurnRow,
        calls: Vec<ToolCall>,
        hook_blocked: &HashMap<String, String>,
        progress: &mut TurnProgress,
    ) -> Result<ExecEnd> {
        if self.cancel_if_requested(turn).await? {
            return Ok(ExecEnd::Aborted);
        }
        let recovering = progress.in_batch;
        if !recovering {
            if calls.is_empty() {
                return Ok(ExecEnd::Continue);
            }
            let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
            progress.in_batch = true;
            if turn.origin == "interactive"
                && !crate::db::turns::save_checkpoint(
                    &mut *tx,
                    &turn.id,
                    &serde_json::to_string(&progress)?,
                )
                .await?
            {
                return Ok(ExecEnd::Aborted);
            }
            let plan_step:Option<i64>=sqlx::query_scalar("SELECT min(completed+1,json_array_length(steps)) FROM chat_plans WHERE turn_id=? AND phase='execute'").bind(&turn.id).fetch_optional(&mut *tx).await?;
            for (index, call) in calls.iter().enumerate() {
                sqlx::query("INSERT INTO tool_runs(request_id,turn_id,step,ordinal,call_json,target,read_only,blocked,status,plan_step) VALUES(?,?,?,?,?,?,?,?,'pending',?)")
                    .bind(uuid::Uuid::new_v4().simple().to_string()).bind(&turn.id).bind(progress.steps_used as i64).bind(index as i64)
                    .bind(Json(call)).bind(target(call)).bind(independent(call)).bind(hook_blocked.get(&call.id)).bind(plan_step).execute(&mut *tx).await?;
            }
            tx.commit().await?;
        }
        let runs: Vec<Run> =
            sqlx::query_as("SELECT * FROM tool_runs WHERE turn_id=? AND step=? AND parent_request IS NULL ORDER BY ordinal")
                .bind(&turn.id)
                .bind(progress.steps_used as i64)
                .fetch_all(&self.db)
                .await?;
        anyhow::ensure!(!runs.is_empty(), "missing tool checkpoint");
        let mut versions = HashMap::new();
        let mut remaining = runs.as_slice();
        while !remaining.is_empty() {
            if self.cancel_if_requested(turn).await? {
                return Ok(ExecEnd::Aborted);
            }
            let size = remaining
                .iter()
                .take_while(|r| r.read_only)
                .count()
                .clamp(1, 4);
            let (group, rest) = remaining.split_at(size);
            let mut pending = Vec::new();
            for run in group {
                pending.push(self.run_one(turn, run, recovering, &versions))
            }
            let results = futures_util::future::join_all(pending).await;
            for (run, result) in group.iter().zip(results) {
                let Some(execution) = result? else {
                    self.interrupt_at(turn, progress, "操作结果待核对").await?;
                    return Ok(ExecEnd::Aborted);
                };
                if !execution.is_error {
                    let args = &execution.call.arguments;
                    if let Some(version) = &execution.file_version
                        && let Some(path) = args["path"].as_str().or(args["to"].as_str())
                    {
                        versions.insert(path.trim().to_owned(), version.clone());
                    }
                    if execution.call.name == "move_file"
                        && execution.file_version.is_some()
                        && let Some(path) = args["from"].as_str()
                    {
                        versions.insert(path.trim().to_owned(), "missing".to_owned());
                    }
                }
                if recovering
                    && sqlx::query_scalar::<_, bool>(
                        "SELECT EXISTS(SELECT 1 FROM messages WHERE turn_id=? AND id=?)",
                    )
                    .bind(&turn.id)
                    .bind(&run.request_id)
                    .fetch_one(&self.db)
                    .await?
                {
                    self.observe_execution(turn, &execution, progress).await;
                    continue;
                }
                if progress.requested_job_call.as_ref() == Some(&execution.call.id)
                    && runs.len() == 1
                {
                    self.finish_requested_job(turn, execution, progress).await?;
                    return Ok(ExecEnd::Aborted);
                }
                self.finish_call(turn, execution, progress).await?;
            }
            remaining = rest;
        }
        progress.in_batch = false;
        if turn.origin == "interactive" {
            crate::db::turns::save_checkpoint(
                &self.db,
                &turn.id,
                &serde_json::to_string(progress)?,
            )
            .await?;
        }
        Ok(ExecEnd::Continue)
    }

    async fn resume_permitted(&self, turn: &TurnRow, run: &Run) -> Result<bool> {
        let call = &run.call_json.0;
        if matches!(call.name.as_str(),"subagent"|"video_generate") && sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM tool_runs WHERE request_id=? AND (remote_job IS NOT NULL OR EXISTS(SELECT 1 FROM subagent_runs s WHERE s.parent_turn_id=tool_runs.turn_id AND s.request_key LIKE tool_runs.request_id || ':%')))").bind(&run.request_id).fetch_one(&self.db).await?{
            return self.automation_still_allowed(turn,call,None).await
        }
        if !run.read_only {
            if run.status == "pending"
                && let Some(row) = crate::db::approvals::for_turn(&self.db, &turn.id)
                    .await?
                    .into_iter()
                    .find(|a| {
                        a.tool_call_id == call.id
                            && a.status == crate::db::status::ApprovalStatus::Allowed
                    })
            {
                return self
                    .automation_still_allowed(turn, call, Some(&row.action_json))
                    .await;
            }
            if run.status != "pending"
                || !matches!(
                    call.name.as_str(),
                    "write_file" | "move_file" | "patch" | "delete_file"
                )
                || !call.arguments["_wency_effect"]["version"].is_string()
            {
                return Ok(false);
            }
            let settings =
                crate::services::settings::load_layers(&self.db, &turn.user_id, &turn.bot_id)
                    .await?
                    .merged;
            if crate::agent::policy::requires_approval(
                &call.name,
                &call.arguments,
                settings.approval_enabled,
                settings.approval_mode,
                self.shell_once(),
                &settings.always_allow_commands,
            )
            .0
            {
                return Ok(false);
            }
        }
        self.automation_still_allowed(turn, call, None).await
    }

    async fn external_key(&self, turn: &TurnRow, run: &Run) -> Result<String> {
        let call = &run.call_json.0;
        if matches!(call.name.as_str(), "image_generate" | "video_generate") {
            let previous:Vec<(String,String)>=sqlx::query_as("SELECT request_id,status FROM tool_runs WHERE turn_id=? AND rowid < (SELECT rowid FROM tool_runs WHERE request_id=?) AND json_extract(call_json,'$.name')=? AND json_extract(call_json,'$.arguments')=json(?) ORDER BY rowid DESC")
                .bind(&turn.id).bind(&run.request_id).bind(&call.name).bind(call.arguments.to_string()).fetch_all(&self.db).await?;
            if let Some((id, _)) = previous
                .into_iter()
                .take_while(|(_, status)| status == "skipped")
                .last()
            {
                return Ok(id);
            }
        }
        Ok(run.request_id.clone())
    }

    async fn run_one(
        &self,
        turn: &TurnRow,
        run: &Run,
        recovering: bool,
        versions: &HashMap<String, String>,
    ) -> Result<Option<ToolExecution>> {
        let call = &run.call_json.0;
        if matches!(run.status.as_str(), "unknown" | "started") && !run.read_only {
            return Ok(None);
        }
        if let Some(result) = &run.result {
            return Ok(Some(ToolExecution {
                call: call.clone(),
                duration_ms: run.duration_ms,
                result: result.clone(),
                is_error: matches!(run.status.as_str(), "error" | "skipped"),
                request_id: Some(run.request_id.clone()),
                file_version: run.file_version.clone(),
                evidence: run.evidence.clone(),
            }));
        }
        let mut blocked = run.blocked.clone();
        let mut adjusted = call.clone();
        if !recovering
            && blocked.is_none()
            && matches!(
                call.name.as_str(),
                "write_file" | "move_file" | "patch" | "delete_file"
            )
            && call.arguments["_wency_effect"].is_object()
            && call.arguments.get("_expected_version").is_none()
        {
            let args = &call.arguments;
            let effect = &mut adjusted.arguments["_wency_effect"];
            if let Some(v) = args["from"].as_str().and_then(|p| versions.get(p.trim())) {
                effect["source"] = json!(v);
            }
            if let Some(v) = args["path"]
                .as_str()
                .or(args["to"].as_str())
                .and_then(|p| versions.get(p.trim()))
            {
                effect["version"] = json!(v);
                effect["kind"] = json!(if v == "missing" { "new" } else { "replace" });
            }
            if adjusted.arguments != call.arguments {
                let settings =
                    crate::services::settings::load_layers(&self.db, &turn.user_id, &turn.bot_id)
                        .await?
                        .merged;
                if !crate::agent::policy::tool_permitted(
                    &call.name,
                    &settings.allowed_tools,
                    &settings.disabled_tools,
                ) || crate::agent::policy::requires_approval(
                    &call.name,
                    &adjusted.arguments,
                    settings.approval_enabled,
                    settings.approval_mode,
                    self.shell_once(),
                    &settings.always_allow_commands,
                )
                .0
                {
                    blocked = Some(super::approval::CHANGED.into());
                }
            }
        }
        let call = &adjusted;
        if recovering
            && blocked.is_none()
            && !self.resume_permitted(turn, run).await.unwrap_or(false)
        {
            blocked = Some(super::approval::CHANGED.into());
        }
        let key = self.external_key(turn, run).await?;
        let task = crate::services::task_budget::current();
        if blocked.is_none()
            && let Some(task) = &task
            && let Err(error) = task.tool(&call.name).await
        {
            self.fail(turn, &error.to_string()).await?;
            return Ok(None);
        }
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        if !run.read_only
            && matches!(
                call.name.as_str(),
                "shell"
                    | "process"
                    | "execute_code"
                    | "write_file"
                    | "patch"
                    | "delete_file"
                    | "move_file"
                    | "make_dir"
            )
        {
            let opaque = matches!(call.name.as_str(), "shell" | "process" | "execute_code");
            let busy=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM tool_runs r JOIN turns t ON t.id=r.turn_id WHERE r.turn_id<>? AND t.user_id=? AND t.workspace_subdir IS ? AND r.read_only=0 AND t.status='running' AND r.status='started' AND (json_extract(r.call_json,'$.name') IN ('shell','process','execute_code') OR (? AND json_extract(r.call_json,'$.name') IN ('write_file','patch','move_file','delete_file','make_dir'))))")
                .bind(&turn.id).bind(&turn.user_id).bind(&turn.workspace_subdir).bind(opaque).fetch_one(&mut *tx).await?;
            if busy {
                blocked = Some("工作区正在执行其他修改，请等待完成后重新读取文件。".into());
            }
        }
        let claimed=sqlx::query("UPDATE tool_runs SET status='started',call_json=? WHERE request_id=? AND (status='pending' OR (status='started' AND read_only=1)) AND EXISTS(SELECT 1 FROM turns WHERE id=tool_runs.turn_id AND status='running' AND cancel_requested=0)")
            .bind(Json(call)).bind(&run.request_id).execute(&mut *tx).await?.rows_affected();
        tx.commit().await?;
        if claimed != 1 {
            return Ok(None);
        }
        let limit = task
            .as_ref()
            .map(|t| t.remaining().unwrap_or_default())
            .unwrap_or(std::time::Duration::from_secs(315360000));
        let deadline = tokio::time::Instant::now() + limit;
        let mut attempts = run.attempts;
        let mut execution = loop {
            attempts += 1;
            sqlx::query("UPDATE tool_runs SET attempts=? WHERE request_id=?")
                .bind(attempts)
                .bind(&run.request_id)
                .execute(&self.db)
                .await?;
            let result = tokio::select! {
                biased;
                _=tokio::time::sleep_until(deadline)=>Err("任务执行超时"),
                execution=REQUEST_ID.scope(key.clone(),self.perform_call(turn,call,blocked.clone()))=>Ok(execution),
                _=cancelled(&self.db,&turn.id)=>Err("操作已停止"),
            };
            let execution = match result {
                Ok(value) => value,
                Err(reason) => {
                    let stopped = if matches!(
                        call.name.as_str(),
                        "shell" | "execute_code" | "browser" | "process"
                    ) || call.name.starts_with("mcp__")
                    {
                        self.registry.executor().cancel_operation(&key).await
                    } else {
                        false
                    };
                    let state = if run.read_only { "skipped" } else { "unknown" };
                    let message = json!({"error":reason,"stop_sent":stopped,"outcome":state});
                    sqlx::query(
                        "UPDATE tool_runs SET status=?,result=?,failure_kind=? WHERE request_id=?",
                    )
                    .bind(state)
                    .bind(message.to_string())
                    .bind(if reason == "操作已停止" {
                        "cancelled"
                    } else {
                        "timeout"
                    })
                    .bind(&run.request_id)
                    .execute(&self.db)
                    .await?;
                    self.emit(turn,"tool.finished",json!({"tool_call_id":call.id,"tool":call.name,"status":state,"output_preview":message.to_string(),"duration_ms":0})).await?;
                    if reason == "任务执行超时" {
                        self.stop_owned(turn).await?;
                        self.fail(turn, reason).await?;
                    }
                    return Ok(None);
                }
            };
            if !execution.is_error || !run.read_only || attempts >= 3 || blocked.is_some() {
                break execution;
            }
            let (kind, _) = failure(call, &execution.result);
            if !matches!(kind, "transient" | "rate_limit") {
                break execution;
            }
            let wait = retry_delay(&execution.result, attempts);
            if wait > std::time::Duration::from_secs(30)
                || wait >= deadline.saturating_duration_since(tokio::time::Instant::now())
            {
                break execution;
            }
            sqlx::query("UPDATE tool_runs SET failure_kind=? WHERE request_id=?")
                .bind(kind)
                .bind(&run.request_id)
                .execute(&self.db)
                .await?;
            tokio::select! {
                _=tokio::time::sleep(wait)=>{},
                _=cancelled(&self.db,&turn.id)=>break execution
            }
            if !self
                .automation_still_allowed(turn, call, None)
                .await
                .unwrap_or(false)
                || self.cancel_if_requested(turn).await?
            {
                break execution;
            }
            if let Some(task) = &task
                && task.tool(&call.name).await.is_err()
            {
                break execution;
            }
        };
        execution.request_id = Some(run.request_id.clone());
        if call.name=="execute_code" && sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM tool_runs WHERE parent_request=? AND read_only=0 AND status IN ('started','unknown'))").bind(&run.request_id).fetch_one(&self.db).await?{
            execution.is_error=true;
            execution.result=json!({"error":"嵌套操作结果待核对","parent":execution.result}).to_string();
        }
        let status = if !execution.is_error {
            "ok"
        } else if !run.read_only && uncertain(&execution.result) {
            "unknown"
        } else {
            "error"
        };
        let kind = if execution.is_error {
            let (kind, hint) = if status == "unknown" {
                ("unknown", "Check the receipt before any further mutation.")
            } else {
                failure(call, &execution.result)
            };
            if let Ok(mut data) = serde_json::from_str::<Value>(&execution.result)
                && data.is_object()
            {
                data["recovery"] = json!({"kind":kind,"action":hint});
                execution.result = data.to_string();
            }
            Some(kind)
        } else {
            None
        };
        let fingerprint = (run.read_only
            || execution.is_error
            || matches!(call.name.as_str(), "shell" | "process" | "read_tool_result"))
        .then(|| {
            let mut args = call.arguments.clone();
            if let Some(fields) = args.as_object_mut() {
                fields.remove("_wency_effect");
            }
            format!(
                "{:x}",
                Sha256::digest(json!([call.name, args, execution.result]).to_string())
            )
        });
        let mut tx = self.db.begin().await?;
        let recorded = sqlx::query("UPDATE tool_runs SET status=?,result=?,duration_ms=?,evidence=? || coalesce(' · ' || evidence,''),file_version=?,fingerprint=?,failure_kind=coalesce(?,failure_kind) WHERE request_id=? AND status='started'")
            .bind(status).bind(&execution.result).bind(execution.duration_ms).bind(&execution.evidence).bind(&execution.file_version).bind(fingerprint).bind(kind).bind(&run.request_id).execute(&mut *tx).await?;
        if recorded.rows_affected() == 1
            && !execution.is_error
            && let Some(v) = &execution.file_version
        {
            super::changes::record(&mut tx, &turn.id, call, v).await?;
        }
        tx.commit().await?;
        if execution.is_error && call.name=="video_generate" && (status=="unknown" || execution.result.contains("video poll")) &&
            sqlx::query("UPDATE tool_runs SET status='pending',result=NULL WHERE request_id=? AND remote_job IS NOT NULL").bind(&run.request_id).execute(&self.db).await?.rows_affected()==1{
            return Ok(None)
        }
        Ok(
            (status != "unknown" && !execution.result.contains("嵌套操作结果待核对"))
                .then_some(execution),
        )
    }
}

fn failure(call: &ToolCall, result: &str) -> (&'static str, &'static str) {
    let s = result.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| s.contains(w));
    if has(&[
        "工作区正在执行其他修改",
        "文件已变化",
        "expected exactly one",
        "conflict",
        "版本已变",
    ]) {
        (
            "conflict",
            "Read the latest version and merge changes before retrying.",
        )
    } else if has(&[
        "permission",
        "forbidden",
        "unauthorized",
        "approval",
        "blocked by",
        "denied",
        "权限",
        "审批",
    ]) {
        (
            "permission",
            "Stop this action. Explain the required permission without bypassing it.",
        )
    } else if has(&["429", "rate limit", "too many requests"]) {
        (
            "rate_limit",
            "Wait for the service window or use an available read-only source.",
        )
    } else if has(&[
        "503",
        "temporarily unavailable",
        "connection refused",
        "network",
    ]) || uncertain(&s)
    {
        (
            "transient",
            "Use a different read method after bounded retries. Check write receipts first.",
        )
    } else if super::acceptance::test(call) {
        (
            "test",
            "Inspect the failing test, fix the cause, then rerun the same suite.",
        )
    } else if has(&[
        "invalid", "required", "argument", "expected", "missing", "参数",
    ]) {
        (
            "arguments",
            "Correct the arguments using the tool schema. Do not repeat them unchanged.",
        )
    } else {
        (
            "operation",
            "Inspect the failure and choose another permitted approach.",
        )
    }
}
fn retry_delay(result: &str, attempt: i64) -> std::time::Duration {
    let seconds = result
        .split_once("retry-after=")
        .and_then(|(_, tail)| {
            tail.split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse::<u64>()
                .ok()
        })
        .unwrap_or(0);
    let ms = seconds
        .saturating_mul(1000)
        .max(200u64 << attempt.clamp(0, 2));
    std::time::Duration::from_millis(ms.saturating_add(rand::random::<u8>() as u64))
}
pub(crate) async fn cancelled(db: &sqlx::SqlitePool, id: &str) {
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if !matches!(
            crate::db::turns::cancel_requested(db, id).await,
            Ok(Some(0))
        ) {
            return;
        }
    }
}

impl AgentRuntime {
    pub(crate) async fn stop_owned(&self, t: &TurnRow) -> Result<()> {
        let family:Vec<String>=sqlx::query_scalar("WITH RECURSIVE family(id) AS (SELECT ? UNION SELECT child_turn_id FROM subagent_runs s JOIN family f ON s.parent_turn_id=f.id WHERE s.user_id=? AND child_turn_id IS NOT NULL) SELECT id FROM family").bind(&t.id).bind(&t.user_id).fetch_all(&self.db).await?;
        for id in family {
            if id != t.id {
                crate::db::turns::cancel(&self.db, &id, &now_iso(), true).await?;
            }
            let Some(row) = crate::db::turns::get_for_user(&self.db, &id, &t.user_id).await? else {
                continue;
            };
            let scope = crate::agent::runtime::turn_scope(&row);
            let ids:Vec<String>=sqlx::query_scalar("SELECT json_extract(result,'$.id') FROM tool_runs WHERE turn_id=? AND status='ok' AND json_extract(call_json,'$.name')='process' AND json_extract(call_json,'$.arguments.action')='start' AND json_valid(result) AND json_type(result,'$.id')='text'").bind(id).fetch_all(&self.db).await?;
            for pid in ids {
                let _ = tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    self.registry.executor().process_kill(&scope, &pid),
                )
                .await;
            }
        }
        Ok(())
    }
}

tokio::task_local! {
    pub(crate) static REQUEST_ID: String;
}
