use super::redact::redact;
use crate::agent::tools::builtin_name;
use crate::db::executions::{self as store, Selection};
use crate::db::models::ExecutionRow;
use crate::db::status::TurnStatus;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use ts_rs::TS;

const MAX_STEPS: usize = 200;
const MAX_RELATED: usize = 100;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Query {
    #[serde(default)]
    filter: store::Filter,
    conversation_id: Option<String>,
    before: Option<String>,
    limit: Option<i64>,
}

#[derive(Serialize, TS)]
pub struct ExecutionPage {
    pub items: Vec<ExecutionSummary>,
    pub next_before: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct DecisionQuery {
    #[serde(default)]
    review_only: bool,
    #[serde(default)]
    offset: i64,
}

#[derive(Serialize, TS)]
pub struct DecisionPage {
    pub items: Vec<store::DecisionItem>,
    pub total: i64,
}

pub async fn decisions(
    state: &AppState,
    device: &crate::auth::Device,
    query: DecisionQuery,
) -> ApiResult<DecisionPage> {
    enabled(state, &device.user_id)?;
    let occupied = state.browser_control.occupied(device).await;
    let mut items = store::decisions(
        &state.db,
        &state.config,
        device,
        query.review_only,
        &occupied,
        30,
        query.offset.max(0),
    )
    .await?;
    let total = if items.is_empty() && query.offset > 0 {
        store::decisions(
            &state.db,
            &state.config,
            device,
            query.review_only,
            &occupied,
            1,
            0,
        )
        .await?
        .first()
        .map_or(0, |i| i.total)
    } else {
        items.first().map_or(0, |i| i.total)
    };
    for item in &mut items {
        item.tool = item.tool.as_deref().map(tool);
        item.title = item
            .title
            .as_deref()
            .map(|value| label(Some(value), "原工作"));
    }
    Ok(DecisionPage { items, total })
}

#[derive(Serialize, TS)]
pub struct ExecutionSummary {
    pub id: String,
    pub conversation_id: String,
    pub first_message_seq: Option<i64>,
    pub goal: String,
    pub bot: String,
    pub origin: String,
    pub status: String,
    pub review_status: Option<String>,
    pub has_changes: bool,
    pub verification: Option<String>,
    pub action: String,
    pub tool: Option<String>,
    pub pending_approvals: i64,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub incomplete: bool,
}

#[derive(Serialize, TS)]
pub struct ExecutionStep {
    pub kind: String,
    pub created_at: String,
    pub tool: Option<String>,
    pub result: Option<String>,
    pub duration_ms: Option<i64>,
}

#[derive(Serialize, TS)]
pub struct ExecutionApproval {
    pub tool: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Serialize, TS)]
pub struct ExecutionParticipant {
    pub turn_id: String,
    pub bot: String,
    pub status: String,
}

#[derive(Serialize, TS)]
pub struct ExecutionFile {
    pub name: String,
    pub size: i64,
    pub message_seq: i64,
    pub input: bool,
}

#[derive(Serialize, TS)]
pub struct ExecutionDetail {
    pub usage: Vec<crate::db::model_choices::UsageLine>,
    pub summary: ExecutionSummary,
    pub steps: Vec<ExecutionStep>,
    pub approvals: Vec<ExecutionApproval>,
    pub participants: Vec<ExecutionParticipant>,
    pub files: Vec<ExecutionFile>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub total_tokens: i64,
    pub cost_usd: Option<f64>,
}

pub(crate) fn label(value: Option<&str>, fallback: &str) -> String {
    static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?ix) (?:密钥|令牌|密码|口令|凭证|私钥|验证码|授权码|密文|秘钥|机密|密保|保密)
          | api[\s_-]*key | api[\s_-]*token | password | passwd | pwd\b | bearer | auth(?:orization)?
          | access[\s_-]*key | private[\s_-]*key | token | secret | credential | cookie | session[\s_-]*id
          | (?:sk-|gh[pousr]_|AKIA|xox[baprs]-|eyJ)[a-zA-Z0-9._-]+ | [a-zA-Z0-9_+-]{24,}
          | [@/\\={}<>`$|] | --\w | [\p{Cc}\p{Cf}]"
    ).expect("valid label policy")
    });
    let Some(line) = value
        .and_then(|s| s.lines().next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return fallback.to_owned();
    };
    if SENSITIVE.is_match(line) || redact(line) != line {
        return format!("{fallback}（已隐藏敏感内容）");
    }
    let mut chars = line.chars();
    let mut short: String = chars.by_ref().take(84).collect();
    if chars.next().is_some() {
        short.push('…');
    }
    short
}

fn tool(value: &str) -> String {
    builtin_name(value).unwrap_or("other").to_owned()
}

fn allowed(value: &str, names: &[&str]) -> String {
    if names.contains(&value) {
        value
    } else {
        "unknown"
    }
    .to_owned()
}

pub(crate) fn summary(row: ExecutionRow) -> ExecutionSummary {
    use TurnStatus::*;
    let action = match row.status {
        Running | Queued if row.pause_requested => "pausing",
        Queued => "queued",
        WaitingApproval if row.pending_questions > 0 => "question",
        WaitingApproval if row.pending_approvals == 0 => "approval_settled",
        WaitingApproval => "approval",
        Running if row.sending => "sending",
        Running => match row.activity.as_deref() {
            Some("message.draft") => "model",
            Some("tool.started") => "tool_started",
            Some("tool.finished") => "tool_finished",
            _ => "running",
        },
        status => status.as_str(),
    };
    let incomplete = row.bot.is_none()
        || row.first_message_seq.is_none()
        || (row.status != Queued && (!row.started || row.started_at.is_none()))
        || (row.status.is_terminal()
            && (row.finished_at.is_none() || row.terminal_event.is_none()))
        || (matches!(action, "tool_started" | "tool_finished") && row.tool.is_none());
    let origin = allowed(
        &row.origin,
        &[
            "interactive",
            "job",
            "heartbeat",
            "webhook",
            "subagent",
            "openai_api",
        ],
    );
    let fallback = match origin.as_str() {
        "interactive" => "对话任务",
        "job" => "定时任务",
        "heartbeat" => "定期检查",
        "webhook" => "外部触发任务",
        "subagent" => "子代理任务",
        "openai_api" => "接口调用",
        _ => "历史任务",
    };
    ExecutionSummary {
        id: row.id,
        conversation_id: row.conversation_id,
        first_message_seq: row.first_message_seq,
        goal: label(row.goal.as_deref(), fallback),
        bot: label(row.bot.as_deref(), "助手"),
        origin,
        status: row.status.as_str().to_owned(),
        review_status: row.decision,
        has_changes: row.has_changes,
        verification: row.verification,
        action: action.to_owned(),
        tool: if matches!(action, "tool_started" | "tool_finished") {
            row.tool.as_deref().map(tool)
        } else {
            None
        },
        pending_approvals: row.pending_approvals,
        created_at: row.created_at,
        started_at: row.started_at,
        finished_at: row.finished_at,
        incomplete,
    }
}

fn enabled(state: &AppState, user: &str) -> ApiResult<()> {
    if !state.config.executions_for(user) {
        return Err(ApiError::Forbidden("管理员启用后即可查看执行记录".into()));
    }
    Ok(())
}

pub async fn list(
    state: &AppState,
    device: &crate::auth::Device,
    query: Query,
) -> ApiResult<ExecutionPage> {
    let user = device.user_id.as_str();
    enabled(state, user)?;
    let limit = query.limit.unwrap_or(20);
    if !(1..=50).contains(&limit) {
        return Err(ApiError::BadRequest("每页可查询 1 至 50 条记录".into()));
    }
    let conversation = query.conversation_id.as_deref();
    let mut tx = state.db.begin().await?;
    let before = if let Some(id) = query.before.as_deref() {
        Some((
            store::cursor(&mut tx, user, id, conversation)
                .await?
                .ok_or_else(|| ApiError::NotFound("分页位置已变化，请刷新列表".into()))?,
            id,
        ))
    } else {
        None
    };
    let mut rows = store::rows(
        &mut tx,
        user,
        Selection {
            reviews: state.config.review_for(user),
            handoff: state.config.browser_enabled
                && state.config.pause_for(user)
                && state.config.permits("browser_handoff", user),
            occupied: state.browser_control.occupied(device).await,
            conversation,
            filter: query.filter,
            before: before.as_ref().map(|(s, i)| (s.as_str(), *i)),
            ..Default::default()
        },
        limit + 1,
    )
    .await?;
    tx.commit().await?;
    let next_before = (rows.len() > limit as usize).then(|| rows[limit as usize - 1].id.clone());
    rows.truncate(limit as usize);
    Ok(ExecutionPage {
        items: rows.into_iter().map(summary).collect(),
        next_before,
    })
}

fn bounded<T>(mut rows: Vec<T>, limit: usize, incomplete: &mut bool) -> Vec<T> {
    *incomplete |= rows.len() > limit;
    rows.truncate(limit);
    rows.reverse();
    rows
}

pub async fn detail(state: &AppState, user: &str, id: &str) -> ApiResult<ExecutionDetail> {
    enabled(state, user)?;
    let mut tx = state.db.begin().await?;
    let row = store::rows(
        &mut tx,
        user,
        Selection {
            reviews: state.config.review_for(user),
            turn: Some(id),
            ..Default::default()
        },
        1,
    )
    .await?
    .pop()
    .ok_or_else(|| ApiError::NotFound("请从任务列表重新选择任务".into()))?;
    let limit = MAX_RELATED as i64 + 1;
    let events = store::events(&mut tx, user, &row, MAX_STEPS as i64 + 1).await?;
    let approvals = store::approvals(&mut tx, user, id, limit).await?;
    let children = store::participants(&mut tx, user, &row, limit).await?;
    let files = store::files(&mut tx, user, &row, limit).await?;
    let usage = crate::db::model_choices::usage(&mut tx, user, id).await?;
    tx.commit().await?;

    let mut incomplete = false;
    let mut steps = Vec::new();
    for event in bounded(events, MAX_STEPS, &mut incomplete) {
        let result = event
            .result
            .filter(|s| matches!(s.as_str(), "ok" | "error" | "blocked" | "denied"));
        incomplete |= !event.valid
            || (event.kind.starts_with("tool.") && event.tool.is_none())
            || (event.kind == "tool.finished" && (result.is_none() || event.duration_ms.is_none()));
        steps.push(ExecutionStep {
            kind: event.kind,
            created_at: event.created_at,
            tool: event.tool.as_deref().map(tool),
            result,
            duration_ms: event.duration_ms,
        });
    }
    let approvals = bounded(approvals, MAX_RELATED, &mut incomplete)
        .into_iter()
        .map(|(name, status, created_at)| ExecutionApproval {
            tool: tool(&name),
            status: allowed(
                &status,
                &[
                    "pending",
                    "allowed",
                    "denied",
                    "skipped",
                    "cancelled",
                    "expired",
                ],
            ),
            created_at,
        })
        .collect();
    let participants = bounded(children, MAX_RELATED, &mut incomplete)
        .into_iter()
        .map(|(turn_id, status, name)| ExecutionParticipant {
            turn_id,
            bot: label(name.as_deref(), "子代理"),
            status: allowed(
                &status,
                &[
                    "queued",
                    "running",
                    "waiting_approval",
                    "paused",
                    "failed",
                    "interrupted",
                    "completed",
                    "cancelled",
                ],
            ),
        })
        .collect();
    let files = bounded(files, MAX_RELATED, &mut incomplete)
        .into_iter()
        .map(|(message_seq, role, name, size)| ExecutionFile {
            message_seq,
            input: role == "user",
            name: label(Some(&name), "附件"),
            size,
        })
        .collect();
    let mut detail = ExecutionDetail {
        usage,
        steps,
        approvals,
        participants,
        files,
        input_tokens: row.input_tokens,
        output_tokens: row.output_tokens,
        total_tokens: row.total_tokens,
        cost_usd: (row.cost_usd > 0.0 && row.cost_usd.is_finite()).then_some(row.cost_usd),
        summary: summary(row),
    };
    detail.summary.incomplete |= incomplete;
    Ok(detail)
}

#[cfg(test)]
mod tests {
    use super::label;
    #[test]
    fn insensitive_titles_are_brief_and_secrets_never_become_titles() {
        assert_eq!(
            label(Some("写一份摘要\n\nAttached files:\nprivate"), "任务"),
            "写一份摘要"
        );
        for text in [
            "密码是abc",
            "Authorization: Basic short",
            "secret=pass",
            "https://user:abc@host",
            "打开 @file.txt",
            "sk-abc123",
            "执行 --token abc",
            "{\"input\":\"raw\"}",
            "请使用 api key 123",
        ] {
            assert_eq!(label(Some(text), "任务"), "任务（已隐藏敏感内容）");
        }
    }
}
