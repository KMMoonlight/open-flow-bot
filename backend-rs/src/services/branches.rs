use crate::{
    db::{self, branches as store, models::MessageRow},
    error::{ApiError, ApiResult},
    routes::conversations::ConversationBranched,
    services::audit,
    state::AppState,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;
use ts_rs::TS;

#[derive(Debug, Serialize, Deserialize, TS)]
pub struct BranchFile {
    pub id: String,
    pub name: String,
    pub size: i64,
    pub message_seq: i64,
}
#[derive(Debug, Serialize, TS)]
pub struct BranchDraft {
    pub source_id: Option<String>,
    pub text: Option<String>,
    pub files: Vec<BranchFile>,
}
#[derive(Debug, Serialize, TS)]
pub struct BranchPreview {
    pub conversation_id: String,
    pub message_seq: i64,
    pub message_count: i64,
    pub first_seq: Option<i64>,
    pub last_seq: Option<i64>,
    pub prompt: String,
    pub files: Vec<BranchFile>,
    pub version: String,
    pub can_create: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redo {
    pub message_seq: i64,
    pub version: String,
    pub client_msg_id: String,
}

fn missing() -> ApiError {
    ApiError::NotFound("请从原对话选择一条任务消息".into())
}
fn changed() -> ApiError {
    ApiError::Conflict("消息或附件已更新，请重新核对分支内容".into())
}

async fn read(
    db: &mut SqliteConnection,
    user: &str,
    cid: &str,
    seq: i64,
    enabled: bool,
) -> ApiResult<(BranchPreview, Vec<MessageRow>, String)> {
    let ctx = db::queue::context(&mut *db, user, cid)
        .await?
        .ok_or_else(missing)?;
    let mut rows = db::messages::final_messages_through(&mut *db, cid, seq).await?;
    let target = rows
        .pop()
        .filter(|m| m.seq == seq && m.role == "user" && !m.id.starts_with("instruction-"))
        .ok_or_else(missing)?;
    if target.turn_id.is_some() && rows.iter().any(|m| m.turn_id == target.turn_id) {
        return Err(missing());
    }
    let mut digest = Sha256::new();
    digest.update(serde_json::to_vec(&(cid, &ctx.bot_id, seq)).map_err(ApiError::internal)?);
    for m in rows.iter().chain([&target]) {
        digest.update(
            serde_json::to_vec(&(
                &m.id,
                m.seq,
                &m.role,
                &m.content,
                &m.tool_calls_json,
                &m.tool_call_id,
                &m.reasoning_json,
            ))
            .map_err(ApiError::internal)?,
        );
    }
    let mut files = Vec::new();
    for f in store::files(db, cid, seq, user).await? {
        digest.update(
            serde_json::to_vec(&(f.message_seq, &f.file_id, &f.name, f.size, f.sha256))
                .map_err(ApiError::internal)?,
        );
        files.push(BranchFile {
            id: f.file_id,
            name: f.name,
            size: f.size,
            message_seq: f.message_seq,
        });
    }
    let input = &target.content;
    let cut = files
        .iter()
        .filter(|f| f.message_seq == seq)
        .filter_map(|f| input.find(&format!(" (file_id: {}, path: ", f.id)))
        .min()
        .and_then(|end| input[..end].rfind("\n\nAttached files:\n- "));
    let prompt = super::context_refs::original(&input[..cut.unwrap_or(input.len())]).to_owned();
    let data = BranchPreview {
        conversation_id: cid.into(),
        message_seq: seq,
        message_count: rows.len() as i64,
        first_seq: rows.first().map(|m| m.seq),
        last_seq: rows.last().map(|m| m.seq),
        prompt,
        files,
        version: format!("{:x}", digest.finalize()),
        can_create: enabled && ctx.available,
    };
    Ok((data, rows, ctx.bot_id))
}
pub async fn preview(
    state: &AppState,
    user: &str,
    cid: &str,
    seq: i64,
) -> ApiResult<BranchPreview> {
    let mut tx = state.db.begin().await?;
    let (data, _, _) = read(&mut tx, user, cid, seq, state.config.redo_for(user)).await?;
    tx.commit().await?;
    Ok(data)
}

pub async fn create(
    state: &AppState,
    user: &str,
    device: &str,
    cid: &str,
    request: Redo,
) -> ApiResult<ConversationBranched> {
    if !state.config.redo_for(user) {
        return Err(ApiError::Forbidden(
            "管理员开启分支重做后即可创建草稿".into(),
        ));
    }
    if request.client_msg_id.trim().is_empty()
        || request.client_msg_id.len() > 128
        || request.version.len() != 64
    {
        return Err(ApiError::BadRequest("请先查看分支预览".into()));
    }
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    if let Some(old) = store::receipt(&mut tx, user, &request.client_msg_id).await? {
        if old.source_id.as_deref() != Some(cid)
            || old.version != request.version
            || old.message_seq != request.message_seq
        {
            return Err(changed());
        }
        return Ok(ConversationBranched {
            id: old.id,
            bot_id: old.bot_id,
            user_id: user.into(),
            title: old.title,
            created_at: old.created_at.clone(),
            updated_at: old.created_at,
            source_conversation_id: cid.into(),
            messages: old.message_count,
        });
    }
    let (preview, rows, bot_id) = read(&mut tx, user, cid, request.message_seq, true).await?;
    if !preview.can_create || preview.version != request.version {
        return Err(changed());
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let now = db::now_iso();
    let title = format!(
        "分支 · {}",
        super::executions::label(Some(&preview.prompt), "新任务")
    );
    db::conversations::create_in(&mut tx, &id, user, &bot_id, &title, &now).await?;
    store::copy(&mut tx, user, &id, &rows).await?;
    store::save(&mut tx, &id, user, &request.client_msg_id, &preview).await?;
    audit::record_scoped(&mut *tx,Some(device),Some(user),Some(&bot_id),"conversation.forked",Some(&id),
    serde_json::json!({"source_id":cid,"seq":preview.message_seq,"messages":preview.message_count,"files":preview.files.len()})).await?;
    tx.commit().await?;
    Ok(ConversationBranched {
        id,
        bot_id,
        user_id: user.into(),
        title,
        created_at: now.clone(),
        updated_at: now,
        source_conversation_id: cid.into(),
        messages: preview.message_count,
    })
}
