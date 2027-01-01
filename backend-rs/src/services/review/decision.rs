use super::{Records, ReviewFile, ReviewLink, TaskReview, link, missing, page, unavailable};
use crate::{
    agent::runtime::TURN_CREATE_LOCK,
    auth::Device,
    db::{
        self,
        models::{QueueContext, ReviewRow, TurnRow},
        reviews as store,
    },
    error::{ApiError, ApiResult},
    events::{Event, stage_event},
    services::{
        audit,
        conversation_queue::{self, Input, fingerprint},
        interactive,
    },
    state::AppState,
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;
use std::{collections::HashSet, path::PathBuf};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub client_msg_id: String,
    pub feedback: String,
    pub file_keys: Vec<String>,
    pub version: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signoff {
    pub version: String,
}

fn check_version(row: &ReviewRow, version: Option<&str>) -> ApiResult<()> {
    if row.signoff_version.as_deref() != version || (row.requested_at.is_some() && !row.pending) {
        return Err(unavailable());
    }
    Ok(())
}

async fn current(db: &mut SqliteConnection, device: &Device, id: &str) -> ApiResult<ReviewRow> {
    if !db::devices::current_in(db, device).await? {
        return Err(ApiError::Forbidden("请重新登录后查看交付".into()));
    }
    store::get(db, &device.user_id, id)
        .await?
        .ok_or_else(missing)
}

fn decided() -> ApiError {
    ApiError::Conflict("已处理这份结果，请刷新查看".into())
}

async fn original(db: &mut SqliteConnection, turn: &TurnRow) -> ApiResult<QueueContext> {
    let ctx = db::queue::context(db, &turn.user_id, &turn.conversation_id)
        .await?
        .filter(|c| c.bot_id == turn.bot_id)
        .ok_or_else(missing)?;
    if !ctx.available {
        return Err(ApiError::Conflict("恢复会话和 Bot 后即可审阅".into()));
    }
    Ok(ctx)
}

async fn note(
    db: &mut SqliteConnection,
    ctx: &QueueContext,
    device: &str,
    id: &str,
    revision: Option<&str>,
) -> ApiResult<Event> {
    let detail = json!({"decision":if revision.is_some(){"changes_requested"}else{"accepted"},"revision_id":revision});
    audit::record_scoped(
        &mut *db,
        Some(device),
        Some(&ctx.user_id),
        Some(&ctx.bot_id),
        "turn.reviewed",
        Some(id),
        detail.clone(),
    )
    .await?;
    Ok(stage_event(db, ctx, "turn.reviewed", Some(id), None, detail).await?)
}

pub async fn accept(
    state: &AppState,
    device: &Device,
    id: &str,
    version: Option<&str>,
) -> ApiResult<TaskReview> {
    let user = &device.user_id;
    let records = Records::load(state, user, id).await?;
    if records
        .row
        .as_ref()
        .and_then(|row| row.signoff_version.as_deref())
        != version
    {
        return Err(unavailable());
    }
    if records.row.as_ref().and_then(|r| r.decision.as_deref()) != Some("accepted") {
        if !records.can_decide(&records.list(state).await?) {
            return Err(unavailable());
        }
        let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
        let ctx = original(&mut tx, &records.turn).await?;
        let current = current(&mut tx, device, id).await?;
        if current.decision.is_none() {
            check_version(&current, version)?;
            if !store::accept(&mut tx, id).await? {
                return Err(decided());
            }
            let event = note(&mut tx, &ctx, &device.id, id, None).await?;
            tx.commit().await?;
            state.bus.publish_event(event);
        } else if current.decision.as_deref() != Some("accepted")
            || current.signoff_version.as_deref() != version
        {
            return Err(decided());
        }
    }
    page(state, user, id).await
}

pub async fn withdraw(
    state: &AppState,
    device: &Device,
    id: &str,
    version: &str,
) -> ApiResult<TaskReview> {
    let user = &device.user_id;
    let turn = super::owned(state, user, id).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let ctx = original(&mut tx, &turn).await?;
    check_version(&current(&mut tx, device, id).await?, Some(version))?;
    if !store::withdraw(&mut tx, id, user, version).await? {
        return Err(decided());
    }
    let detail = json!({"version":version});
    audit::record_scoped(
        &mut *tx,
        Some(&device.id),
        Some(user),
        Some(&ctx.bot_id),
        "turn.review_withdrawn",
        Some(id),
        detail.clone(),
    )
    .await?;
    let event = stage_event(
        &mut tx,
        &ctx,
        "turn.review_withdrawn",
        Some(id),
        None,
        detail,
    )
    .await?;
    tx.commit().await?;
    state.bus.publish_event(event);
    page(state, user, id).await
}

struct Selected {
    id: String,
    name: String,
    digest: String,
    path: PathBuf,
    size: i64,
    existing: bool,
    staged: Option<tempfile::TempPath>,
}

impl Selected {
    async fn prepare(
        state: &AppState,
        records: &Records,
        file: &ReviewFile,
        text: &mut String,
        budget: &mut usize,
    ) -> ApiResult<Self> {
        let bytes = records.bytes(state, file).await?;
        let size = bytes.len() as i64;
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let dir = state.config.files_dir_for_user(&records.turn.user_id);
        let name = file
            .path
            .rsplit('/')
            .next()
            .unwrap_or("result")
            .chars()
            .take(200)
            .collect::<String>();
        let original = records
            .outputs
            .iter()
            .find(|r| Some(r.id.as_str()) == file.key.strip_prefix("file-"));
        let (id, path) = original
            .map(|r| (r.id.clone(), PathBuf::from(&r.path)))
            .unwrap_or_else(|| (Uuid::new_v4().simple().to_string(), dir.join(&digest)));
        text.push_str(&format!(
            "- {} (file_id: {id}, path: {})\n",
            json!(file.path),
            path.display()
        ));
        if *budget > 0 && !bytes.contains(&0) {
            if let Ok(s) = std::str::from_utf8(&bytes) {
                let preview = s.chars().take((*budget).min(8000)).collect::<String>();
                *budget -= preview.chars().count();
                text.push_str(&format!("  Extracted text preview:\n<<<\n{preview}\n>>>\n"));
            }
        }
        let staged = if original.is_some() {
            None
        } else {
            tokio::fs::create_dir_all(&dir)
                .await
                .map_err(ApiError::internal)?;
            let temp = tempfile::NamedTempFile::new_in(dir)
                .map_err(ApiError::internal)?
                .into_temp_path();
            tokio::fs::write(&temp, bytes)
                .await
                .map_err(ApiError::internal)?;
            Some(temp)
        };
        Ok(Self {
            id,
            name,
            path,
            digest,
            size,
            existing: original.is_some(),
            staged,
        })
    }

    async fn attach(&mut self, db: &mut SqliteConnection, user: &str, quota: i64) -> ApiResult<()> {
        if self.existing {
            return Ok(());
        }
        if quota > 0
            && !db::files::exists_with_digest(&mut *db, user, &self.digest).await?
            && db::files::used_bytes(&mut *db, user).await? + self.size > quota
        {
            return Err(ApiError::PayloadTooLarge("请腾出文件空间后重试".into()));
        }
        let mime = mime_guess::from_path(&self.name).first_or_octet_stream();
        db::files::create(
            &mut *db,
            &self.id,
            user,
            &self.digest,
            &self.name,
            mime.as_ref(),
            self.size,
            &self.path.to_string_lossy(),
            &db::now_iso(),
        )
        .await?;
        Ok(())
    }

    async fn persist(self) -> ApiResult<()> {
        if let Some(temp) = self.staged {
            match temp.persist_noclobber(&self.path) {
                Ok(()) => {}
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let meta = tokio::fs::symlink_metadata(&self.path)
                        .await
                        .map_err(|_| unavailable())?;
                    if !meta.is_file() || meta.len() as i64 != self.size {
                        return Err(unavailable());
                    }
                    let bytes = tokio::fs::read(&self.path)
                        .await
                        .map_err(|_| unavailable())?;
                    if format!("{:x}", Sha256::digest(bytes)) != self.digest {
                        return Err(unavailable());
                    }
                }
                Err(e) => return Err(ApiError::internal(e)),
            }
        }
        Ok(())
    }
}

fn receipt(row: &ReviewRow, request: &Revision, hash: &str) -> ApiResult<Option<String>> {
    if row.decision.is_none() {
        return Ok(None);
    }
    if row.request_id.as_deref() == Some(&request.client_msg_id)
        && row.request_hash.as_deref() == Some(hash)
    {
        return row.revision_id.clone().map(Some).ok_or_else(missing);
    }
    Err(decided())
}

pub async fn revise(
    state: &AppState,
    device: &Device,
    id: &str,
    request: Revision,
) -> ApiResult<ReviewLink> {
    let user = &device.user_id;
    let feedback = request.feedback.trim();
    if request.client_msg_id.trim().is_empty()
        || request.client_msg_id.len() > 128
        || feedback.is_empty()
        || feedback.chars().count() > 4000
        || request.file_keys.len() > conversation_queue::MAX_FILES
        || request.file_keys.iter().collect::<HashSet<_>>().len() != request.file_keys.len()
    {
        return Err(ApiError::BadRequest(
            "请填写 1 至 4000 字的修改要求，最多选择 16 个文件".into(),
        ));
    }
    let hash = fingerprint(feedback, &request.file_keys);
    let records = Records::load(state, user, id).await?;
    let row = records.row.as_ref().ok_or_else(unavailable)?;
    if row.signoff_version != request.version {
        return Err(unavailable());
    }
    if let Some(old) = receipt(row, &request, &hash)? {
        return link(state, user, Some(&old)).await?.ok_or_else(missing);
    }
    check_version(row, request.version.as_deref())?;
    let files = records.list(state).await?;
    if !records.can_decide(&files) {
        return Err(unavailable());
    }
    let mut budget = 24_000;
    let mut total = 0;
    let mut selected = Vec::new();
    let mut text = if request.file_keys.is_empty() {
        let original = row
            .delivery_text
            .as_deref()
            .ok_or_else(|| ApiError::BadRequest("请选择要修改的文件".into()))?;
        format!(
            "{feedback}\n\n待修改的原文\n\n> {}",
            original.replace('\n', "\n> ")
        )
    } else {
        format!("{feedback}\n\nAttached files:\n")
    };
    for key in &request.file_keys {
        let file = files.iter().find(|f| &f.key == key).ok_or_else(missing)?;
        if !file.can_select {
            return Err(unavailable());
        }
        total += file.size.ok_or_else(unavailable)?;
        if total > 16 * 1024 * 1024 {
            return Err(ApiError::PayloadTooLarge(
                "请选择合计 16 MB 以内的文件".into(),
            ));
        }
        selected.push(Selected::prepare(state, &records, file, &mut text, &mut budget).await?);
    }
    let input = Input {
        timezone: None,
        model_choice: None,
        require_review: row.pending,
        client_msg_id: format!("review-{}", Uuid::new_v4().simple()),
        text: feedback.to_owned(),
        attachments: selected.iter().map(|s| s.id.clone()).collect(),
    };
    let _admission = crate::services::file_admission::lock(user).await;
    let _guard = TURN_CREATE_LOCK.lock().await;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let parent = original(&mut tx, &records.turn).await?;
    let current = current(&mut tx, device, id).await?;
    if let Some(old) = receipt(&current, &request, &hash)? {
        tx.rollback().await?;
        return link(state, user, Some(&old)).await?.ok_or_else(missing);
    }
    check_version(&current, request.version.as_deref())?;
    if current.finish_json != row.finish_json || current.scope != row.scope {
        return Err(unavailable());
    }
    let limit = state.config.max_concurrent_turns_per_user;
    if let Some(limit) = db::account_limits::reached_turn_limit(&mut *tx, user, limit).await? {
        return Err(conversation_queue::QueueError::Capacity(limit).into());
    }
    if !selected.is_empty() {
        let quota = db::account_limits::storage_limit(
            &mut *tx,
            user,
            state.config.user_storage_quota_bytes,
        )
        .await?;
        for file in &mut selected {
            file.attach(&mut tx, user, quota).await?;
        }
    }
    let cid = Uuid::new_v4().simple().to_string();
    db::conversations::create_in(
        &mut tx,
        &cid,
        user,
        &parent.bot_id,
        "修改交付结果",
        &db::now_iso(),
    )
    .await?;
    let ctx = db::queue::context(&mut tx, user, &cid)
        .await?
        .ok_or_else(missing)?;
    if !interactive::files_available(&mut tx, &ctx, &input).await? {
        return Err(unavailable());
    }
    let model =
        crate::services::model_choices::resolve(state, &mut tx, user, &ctx.bot_id, &input, &text)
            .await?;
    let stored = interactive::store(
        &mut tx,
        &ctx,
        &input,
        &text,
        Some(&device.id),
        None,
        Some(&model),
    )
    .await?;
    let revision = &stored.turn.id;
    if !store::revise(
        &mut tx,
        id,
        revision,
        &request.client_msg_id,
        &hash,
        &request.file_keys,
    )
    .await?
    {
        return Err(decided());
    }
    let event = note(&mut tx, &parent, &device.id, id, Some(revision)).await?;
    for file in selected {
        file.persist().await?;
    }
    tx.commit().await?;
    state.bus.publish_event(event);
    let turn = stored.publish(state, &text);
    state.runtime.start_turn(turn.id.clone());
    Ok(ReviewLink {
        turn_id: turn.id,
        conversation_id: cid,
    })
}
