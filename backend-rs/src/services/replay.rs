use super::{
    model_choices::{self, ModelChoice},
    redact::Redactor,
};
use crate::{
    agent::{
        turn::execute::target,
        types::{Message, ProviderEvent, ToolCall},
    },
    db::models::TurnRow,
    error::{ApiError, ApiResult},
    state::AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{SqlitePool, types::Json};
use ts_rs::TS;

#[derive(Serialize, Deserialize)]
struct Snapshot {
    messages: Vec<Message>,
    tools: Vec<Value>,
}

pub(crate) async fn invalidate(
    db: &mut sqlx::SqliteConnection,
    conversation: &str,
    first: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT OR IGNORE INTO invalidated_replays(turn_id)
        SELECT id FROM turns WHERE conversation_id=?1 AND rowid>=coalesce(
            (SELECT rowid FROM turns WHERE conversation_id=?1 AND id=?2),0)",
    )
    .bind(conversation)
    .bind(first)
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "DELETE FROM decision_frames WHERE attempt IN (
        SELECT a.seq FROM provider_attempts a JOIN turns t ON t.id=a.turn_id
        JOIN invalidated_replays i ON i.turn_id=t.id WHERE t.conversation_id=?)",
    )
    .bind(conversation)
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn capture(
    db: &SqlitePool,
    record: i64,
    step: i64,
    messages: &[Message],
    tools: &[Value],
    guard: &Redactor,
) -> anyhow::Result<()> {
    let preview = messages
        .iter()
        .rev()
        .find(|m| matches!(m.role.as_str(), "tool" | "user"))
        .map(|m| m.content.chars().take(1600).collect::<String>())
        .unwrap_or_default();
    let mut snapshot = None;
    if !messages.iter().any(|m| !m.images.is_empty()) {
        let mut messages = messages.to_vec();
        for m in &mut messages {
            m.reasoning.clear();
        }
        let mut tools = tools.to_vec();
        for t in &mut tools {
            guard.clean_external(t);
        }
        let raw = serde_json::to_string(&Snapshot { messages, tools })?;
        if raw.len() <= 2_000_000 {
            snapshot = Some(raw);
        }
    }
    sqlx::query("INSERT INTO decision_frames(attempt,step,input_preview,snapshot)
        SELECT ?1,?2,?3,?4 WHERE NOT EXISTS (
            SELECT 1 FROM provider_attempts a JOIN invalidated_replays i ON a.turn_id=i.turn_id WHERE a.seq=?1)")
        .bind(record)
        .bind(step)
        .bind(preview)
        .bind(snapshot)
        .execute(db)
        .await?;
    Ok(())
}

pub(crate) async fn finish(
    db: &SqlitePool,
    record: i64,
    text: &str,
    calls: &[ToolCall],
) -> anyhow::Result<()> {
    let actions: Vec<_> = calls.iter().map(target).collect();
    sqlx::query("UPDATE decision_frames SET output=?,actions=? WHERE attempt=?")
        .bind(text.chars().take(4000).collect::<String>())
        .bind(Json(actions))
        .bind(record)
        .execute(db)
        .await?;
    Ok(())
}

#[derive(Serialize, TS)]
pub struct ReplayFrame {
    pub attempt: i64,
    pub step: i64,
    pub provider: String,
    pub model: String,
    pub input: String,
    pub output: String,
    pub actions: Vec<String>,
    pub receipts: Vec<String>,
    pub comparable: bool,
}

#[derive(Serialize, TS)]
pub struct Replay {
    pub frames: Vec<ReplayFrame>,
    pub models: Vec<ModelChoice>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    attempt: i64,
    choice: ModelChoice,
    instruction: String,
}

#[derive(Serialize, TS)]
pub struct Prediction {
    pub output: String,
    pub actions: Vec<String>,
    pub tokens: Option<i64>,
}

async fn access(
    s: &AppState,
    user: &str,
    id: &str,
) -> ApiResult<(TurnRow, model_choices::ModelMenu)> {
    if !s.config.executions_for(user) {
        return Err(ApiError::Forbidden("管理员启用后即可查看执行记录".into()));
    }
    let turn = crate::db::turns::get_for_user(&s.db, id, user)
        .await?
        .ok_or_else(|| ApiError::NotFound("未找到任务".into()))?;
    let mut conn = s.db.acquire().await?;
    let menu = model_choices::menu(
        s,
        &mut conn,
        user,
        &turn.bot_id,
        Some(&turn.conversation_id),
    )
    .await?;
    Ok((turn, menu))
}

#[derive(sqlx::FromRow)]
struct Record {
    attempt: i64,
    step: i64,
    provider: String,
    model: String,
    input_preview: String,
    output: String,
    actions: Json<Vec<String>>,
    comparable: bool,
    finished: bool,
}

pub async fn list(s: &AppState, user: &str, id: &str) -> ApiResult<Replay> {
    let (_, menu) = access(s, user, id).await?;
    let guard = Redactor::load(&s.db, &s.config, user)
        .await
        .map_err(ApiError::internal)?;
    let records:Vec<Record>=sqlx::query_as("SELECT d.attempt,d.step,a.provider,a.model,d.input_preview,d.output,d.actions,d.snapshot IS NOT NULL AS comparable,a.finished
      FROM decision_frames d JOIN provider_attempts a ON a.seq=d.attempt WHERE a.turn_id=? ORDER BY d.attempt").bind(id).fetch_all(&s.db).await?;
    let receipts:Vec<(i64,String,String,String,Option<String>)>=sqlx::query_as("SELECT step,target,status,request_id,coalesce(evidence,substr(result,1,400)) FROM tool_runs WHERE turn_id=? ORDER BY step,ordinal").bind(id).fetch_all(&s.db).await?;
    let frames = records
        .into_iter()
        .map(|r| ReplayFrame {
            attempt: r.attempt,
            step: r.step,
            provider: r.provider,
            model: r.model,
            input: guard.external(&r.input_preview),
            output: guard.external(&r.output),
            actions: r.actions.iter().map(|a| guard.external(a)).collect(),
            receipts: receipts
                .iter()
                .filter(|(step, ..)| r.finished && *step == r.step)
                .map(|(_, target, status, key, result)| {
                    let status = match status.as_str() {
                        "ok" => "已完成",
                        "error" => "失败",
                        "confirmed" => "本人已核对",
                        "skipped" => "已跳过",
                        "pending" => "待执行",
                        _ => "待核对",
                    };
                    guard.external(&format!(
                        "{target} · {status} · {key}\n{}",
                        result.as_deref().unwrap_or_default()
                    ))
                })
                .collect(),
            comparable: r.comparable,
        })
        .collect();
    let models = menu
        .options
        .into_iter()
        .map(|o| ModelChoice {
            provider: o.provider,
            model: o.model,
            effort: None,
        })
        .collect();
    Ok(Replay { frames, models })
}

async fn reserve(
    db: &SqlitePool,
    user: &str,
    daily: i64,
    input: i64,
    max_output: u32,
    attempt: i64,
) -> ApiResult<(i64, u32)> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let now = crate::db::now_iso();
    let mut output = i64::from(max_output);
    if daily > 0 {
        let since = format!("{}T00:00:00.000Z", &now[..10]);
        let used = crate::db::turns::tokens_since(&mut *tx, user, &since).await?;
        output = output.min(daily - used - input);
    }
    if output <= 0 {
        return Err(ApiError::TooManyRequests("今日可用额度不足".into()));
    }
    let key = sqlx::query_scalar("INSERT INTO comparison_usage(user_id,created_at,token_hold)
        SELECT ?,?,? WHERE EXISTS (SELECT 1 FROM decision_frames WHERE attempt=? AND snapshot IS NOT NULL) RETURNING id")
        .bind(user).bind(now).bind(input + output).bind(attempt).fetch_optional(&mut *tx).await?
        .ok_or_else(|| ApiError::NotFound("未找到可对比的步骤".into()))?;
    tx.commit().await?;
    Ok((key, output as u32))
}

pub async fn compare(
    s: &AppState,
    user: &str,
    id: &str,
    body: Comparison,
) -> ApiResult<Prediction> {
    let state = s.clone();
    let user = user.to_owned();
    let id = id.to_owned();
    tokio::spawn(async move { run_comparison(&state, &user, &id, body).await })
        .await
        .map_err(ApiError::internal)?
}

async fn run_comparison(
    s: &AppState,
    user: &str,
    id: &str,
    body: Comparison,
) -> ApiResult<Prediction> {
    let (turn, menu) = access(s, user, id).await?;
    let choice = &body.choice;
    if !menu.check(choice) || choice.effort.is_some() || body.instruction.chars().count() > 2000 {
        return Err(ApiError::BadRequest(
            "请选择可用模型，附加要求限 2000 字".into(),
        ));
    }
    let Json(mut snapshot):Json<Snapshot>=sqlx::query_scalar("SELECT d.snapshot FROM decision_frames d JOIN provider_attempts a ON a.seq=d.attempt WHERE d.attempt=? AND a.turn_id=? AND d.snapshot IS NOT NULL")
        .bind(body.attempt).bind(id).fetch_optional(&s.db).await?.ok_or_else(||ApiError::NotFound("未找到可对比的步骤".into()))?;
    let guard = Redactor::load(&s.db, &s.config, user)
        .await
        .map_err(ApiError::internal)?;
    if menu.budget_blocked(&body.instruction) {
        return Err(ApiError::TooManyRequests("今日可用额度不足".into()));
    }
    if !body.instruction.trim().is_empty() {
        snapshot
            .messages
            .push(Message::user(guard.external(body.instruction.trim())));
    }
    let mut options = super::model_profiles::resolve(&s.runtime, &choice.provider, &choice.model)
        .await?
        .options();
    let settings = super::settings::load_layers(&s.db, user, &turn.bot_id)
        .await?
        .merged;
    let input = super::tokens::estimate_messages(&snapshot.messages)
        + snapshot
            .tools
            .iter()
            .map(|t| super::tokens::estimate(&t.to_string()))
            .sum::<i64>();
    let bound = super::model_budget::input_bound(&snapshot.messages, &snapshot.tools)
        .map_err(ApiError::internal)?;
    let (key, cap) = reserve(
        &s.db,
        user,
        settings.daily_token_budget,
        bound,
        options.max_output_tokens.unwrap_or(2048).min(2048),
        body.attempt,
    )
    .await?;
    options.max_output_tokens = Some(cap);
    let provider = super::model_budget::for_user(
        &s.db,
        &s.config,
        user,
        s.runtime.providers.get(&choice.provider),
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel(32);
    let call = provider.stream_with_options(
        snapshot.messages,
        snapshot.tools,
        &choice.model,
        options,
        tx,
    );
    let mut prediction = Prediction {
        output: String::new(),
        actions: vec![],
        tokens: None,
    };
    let mut usage = None;
    let mut tool_tokens = 0;
    let collect = async {
        while let Some(event) = rx.recv().await {
            match event {
                ProviderEvent::Text(text) => {
                    if prediction.output.len() < 65536 {
                        prediction.output.push_str(&text)
                    }
                }
                ProviderEvent::ToolCalls(calls) => {
                    tool_tokens += super::tokens::estimate(&serde_json::json!(calls).to_string());
                    prediction.actions = calls.iter().map(|c| guard.external(&target(c))).collect()
                }
                ProviderEvent::Usage {
                    input_tokens,
                    output_tokens,
                } if input_tokens >= 0
                    && output_tokens >= 0
                    && (input_tokens > 0 || output_tokens > 0) =>
                {
                    usage = Some((input_tokens, output_tokens));
                }
                _ => {}
            }
        }
    };
    let response = tokio::time::timeout(std::time::Duration::from_secs(90), async {
        tokio::join!(call, collect).0
    })
    .await;
    let generated = super::tokens::estimate(&prediction.output) + tool_tokens;
    let (i, o) = usage.unwrap_or_else(|| {
        if generated > 0 || matches!(response, Ok(Ok(_))) {
            (input, generated)
        } else {
            (0, 0)
        }
    });
    let cost = (i as f64 * settings.input_cost_per_million
        + o as f64 * settings.output_cost_per_million)
        / 1_000_000.;
    sqlx::query("UPDATE comparison_usage SET token_hold=0,input_tokens=?,output_tokens=?,cost_usd=? WHERE id=?")
        .bind(i).bind(o).bind(cost).bind(key).execute(&s.db).await?;
    prediction.tokens = usage.map(|(i, o)| i.saturating_add(o));
    response
        .map_err(|_| ApiError::ServiceUnavailable("对比超时，请稍后再试".into()))?
        .map_err(|e| ApiError::ServiceUnavailable(guard.external(&e.to_string())))?;
    prediction.output = guard.external(&prediction.output);
    let _ = super::audit::record_scoped(
        &s.db,
        None,
        Some(user),
        None,
        "execution.compared",
        Some(id),
        serde_json::json!({
            "attempt": body.attempt, "provider": choice.provider, "model": choice.model,
            "tokens": i.saturating_add(o), "estimated": usage.is_none()
        }),
    )
    .await;
    Ok(prediction)
}
