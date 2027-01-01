use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool, types::Json};
use ts_rs::TS;

use super::conversation_queue::{Input, QueueError};

#[derive(Debug, Serialize, TS)]
pub struct ChatPlan {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub checks: Option<Vec<PlanCheck>>,
    pub phase: String,
    pub steps: Vec<String>,
    pub completed: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PlanCheck {
    pub status: String,
    pub result: String,
    pub evidence: Vec<String>,
}

#[derive(sqlx::FromRow)]
pub(crate) struct Plan {
    pub turn_id: String,
    pub checks: Json<Vec<PlanCheck>>,
    pub phase: String,
    pub body: String,
    pub steps: Json<Vec<String>>,
    pub completed: i64,
}

impl From<Plan> for ChatPlan {
    fn from(row: Plan) -> Self {
        Self {
            phase: row.phase,
            checks: (!row.checks.is_empty()).then_some(row.checks.0),
            steps: row.steps.0,
            completed: row.completed,
        }
    }
}

pub(crate) async fn get(db: &SqlitePool, turn: &str) -> Result<Option<Plan>, sqlx::Error> {
    sqlx::query_as(
        "SELECT turn_id,phase,body,steps,completed,checks FROM chat_plans WHERE turn_id=?",
    )
    .bind(turn)
    .fetch_optional(db)
    .await
}

pub(crate) fn starts(text: &str) -> bool {
    text.split_whitespace().next() == Some("/plan")
}

pub(crate) async fn pending(
    db: &mut SqliteConnection,
    cid: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT turn_id FROM (SELECT turn_id,phase FROM chat_plans WHERE conversation_id=? ORDER BY rowid DESC LIMIT 1) WHERE phase='draft'")
        .bind(cid).fetch_optional(db).await
}

pub(crate) async fn attach(
    db: &mut SqliteConnection,
    cid: &str,
    turn: &str,
    input: &Input,
    revision: Option<&str>,
) -> Result<(), QueueError> {
    let previous = pending(db, cid).await?;
    if revision.is_some() && previous.as_deref() != revision {
        return Err(QueueError::Conflict(
            "计划已更新，请查看最新版本后再发送".into(),
        ));
    }
    let text = input.text.trim();
    if previous.is_none() && !starts(text) {
        return Ok(());
    }
    if text == "/plan" {
        return Err(QueueError::Invalid("在 /plan 后输入想完成的任务"));
    }
    let phase = match text {
        "确认执行" | "执行" | "开始执行" | "/plan run" => "execute",
        "取消计划" | "/plan cancel" => "cancelled",
        _ => "draft",
    };
    if phase != "draft" && (revision.is_none() || !input.attachments.is_empty()) {
        return Err(QueueError::Conflict(
            "请查看当前计划后单独发送确认或取消指令".into(),
        ));
    }
    let (body, steps) = if phase == "execute" {
        let plan: Option<(String, Json<Vec<String>>)> = sqlx::query_as(
            "SELECT p.body,p.steps FROM chat_plans p JOIN turns t ON t.id=p.turn_id WHERE p.turn_id=? AND t.status='completed' AND p.steps != '[]'
              AND EXISTS(SELECT 1 FROM messages m WHERE m.turn_id=p.turn_id AND m.role='assistant' AND m.content=p.body AND m.draft_content IS NULL)"
        ).bind(revision).fetch_optional(&mut *db).await?;
        plan.ok_or_else(|| QueueError::Conflict("请先让助手列出完整的编号步骤，再确认执行".into()))?
    } else {
        (String::new(), Json(Vec::new()))
    };
    sqlx::query("INSERT INTO chat_plans(turn_id,conversation_id,phase,revision,body,steps) VALUES(?,?,?,?,?,?)")
        .bind(turn).bind(cid).bind(phase).bind(previous).bind(body).bind(steps)
        .execute(&mut *db).await?;
    if phase == "execute" {
        sqlx::query("UPDATE chat_plans SET (completed,checks)=(SELECT completed,checks FROM chat_plans WHERE turn_id=?) WHERE turn_id=?").bind(revision).bind(turn).execute(db).await?;
    }
    Ok(())
}

pub(crate) fn steps(text: &str) -> Vec<String> {
    let mut steps = Vec::new();
    let mut code = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with("~~~") || line.starts_with("```") {
            code = !code;
            continue;
        }
        if code {
            continue;
        }
        let line = line.trim_start_matches("**");
        let Some((number, title)) = line.split_once(['.', '、', ')', '）', '．']) else {
            continue;
        };
        let Ok(number) = number.parse::<usize>() else {
            continue;
        };
        if number != steps.len() + 1 {
            return Vec::new();
        }
        let title = title.trim().trim_matches('*').trim();
        if title.is_empty() || steps.len() >= 20 || title.chars().count() > 500 {
            return Vec::new();
        }
        steps.push(title.to_owned());
    }
    steps
}

pub(crate) async fn save_draft(db: &SqlitePool, turn: &str, text: &str) -> Result<(), sqlx::Error> {
    let items = steps(text);
    let prior: Option<Plan> = sqlx::query_as(
        "SELECT p.turn_id,p.checks,p.phase,p.body,p.steps,p.completed
         FROM chat_plans c JOIN chat_plans p ON p.turn_id=c.revision AND p.conversation_id=c.conversation_id
         WHERE c.turn_id=? AND c.phase='draft' AND p.completed>0"
    ).bind(turn).fetch_optional(db).await?;
    let mut checks = Vec::new();
    if let Some(old) = prior {
        let count = items
            .iter()
            .zip(old.steps.iter())
            .take(old.completed as usize)
            .take_while(|(new, prev)| new == prev)
            .count();
        checks.extend(old.checks.0.into_iter().take(count));
    }
    sqlx::query("UPDATE chat_plans SET body=?,steps=?,completed=?,checks=? WHERE turn_id=? AND phase='draft'")
        .bind(text)
        .bind(Json(items))
        .bind(checks.len() as i64)
        .bind(Json(checks))
        .bind(turn)
        .execute(db)
        .await?;
    Ok(())
}

pub(crate) async fn verify(
    runtime: &crate::agent::runtime::AgentRuntime,
    turn: &crate::db::models::TurnRow,
    plan: &mut Plan,
    report: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let total = plan.steps.len() as i64;
    let step = (plan.completed + 1).min(total);
    if step <= 0 || (report.is_some() && plan.completed >= total) {
        return Ok(false);
    }
    let db = &runtime.db;
    let verdict = crate::agent::turn::acceptance::check(
        runtime,
        turn,
        &plan.steps[step as usize - 1],
        Some(step),
        report.is_none(),
    )
    .await?;
    let evidence = verdict.evidence;
    let blocked = verdict.blocked.is_some();
    if report.is_none() && !blocked && plan.completed == total {
        return Ok(true);
    }
    let accepted = !blocked && report.is_some();
    let status = if !accepted {
        "blocked"
    } else if evidence.is_empty() {
        "reported"
    } else {
        "verified"
    };
    let mut checks = plan.checks.0.clone();
    checks.truncate(step as usize - 1);
    checks.push(PlanCheck {
        status: status.into(),
        result: report.unwrap_or_default().chars().take(600).collect(),
        evidence,
    });
    let completed = if accepted { step } else { step - 1 };
    let changed=sqlx::query(
        "UPDATE chat_plans SET completed=?, checks=? WHERE turn_id=? AND phase='execute' AND completed=? AND EXISTS(SELECT 1 FROM turns WHERE id=? AND status='running' AND cancel_requested=0)"
    ).bind(completed).bind(Json(&checks)).bind(&plan.turn_id).bind(plan.completed).bind(&plan.turn_id).execute(db).await?.rows_affected();
    if changed == 1 {
        plan.completed = completed;
        plan.checks = Json(checks);
    }
    Ok(changed == 1 && accepted)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_command_and_numbered_steps() {
        assert!(starts("  /plan\n写报告"));
        assert!(!starts("/planet"));
        assert!(steps("1. 读取\n3. 保存").is_empty());
        assert!(steps("1. 读取\n2. 保存\n1. 重复").is_empty());
        assert!(!starts("解释 /plan"));
        assert_eq!(
            steps("建议\n1. **阅读代码**\n2、修改\n3) 核对"),
            ["阅读代码", "修改", "核对"]
        );
        assert!(steps("先选哪一个？\n```\n1. 示例\n```").is_empty());
    }
}
