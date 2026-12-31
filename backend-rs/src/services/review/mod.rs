mod decision;
pub(crate) mod evidence;
pub use decision::{Revision, Signoff, accept, revise, withdraw};

use crate::{
    agent::runtime::turn_scope,
    db::{
        self,
        models::{FileRow, ReviewCheck, ReviewRow, TurnRow},
        reviews as store,
        status::TurnStatus,
    },
    error::{ApiError, ApiResult},
    executor::snapshots::review::{
        Availability, Capture, Change, Content, DOWNLOAD_LIMIT, MAX_FILES, Request, TEXT_LIMIT,
        Version, valid_path,
    },
    state::AppState,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;
use ts_rs::TS;

#[derive(Serialize, TS)]
pub struct ReviewLink {
    pub turn_id: String,
    pub conversation_id: String,
}
#[derive(Serialize, TS)]
pub struct ReviewFile {
    pub key: String,
    pub path: String,
    pub kind: String,
    pub reason: Option<String>,
    pub size: Option<u64>,
    pub old_size: Option<u64>,
    pub can_diff: bool,
    pub can_preview: bool,
    pub can_download: bool,
    pub can_select: bool,
}

#[derive(Clone, Debug, Serialize, TS)]
pub struct ChatOutput {
    pub key: String,
    pub kind: String,
    pub path: String,
    pub size: u64,
}
#[derive(Serialize, TS)]
pub struct TaskReview {
    pub turn_id: String,
    pub requested_at: Option<String>,
    pub signoff_version: Option<String>,
    pub withdrawn_at: Option<String>,
    pub invalidated_at: Option<String>,
    pub delivery_text: Option<String>,
    pub pending: bool,
    pub workspace_subdir: Option<String>,
    pub shared: bool,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub baseline: Option<String>,
    pub end: Option<String>,
    pub version: Option<String>,
    pub base_available: bool,
    pub end_available: bool,
    pub current: Option<bool>,
    pub partial: bool,
    pub verification: String,
    pub checks: Vec<ReviewCheck>,
    pub files: Vec<ReviewFile>,
    pub can_decide: bool,
    pub decision: Option<String>,
    pub decided_at: Option<String>,
    pub revision: Option<ReviewLink>,
    pub parent: Option<ReviewLink>,
}
#[derive(Serialize, TS)]
pub struct ReviewText {
    pub text: String,
    pub truncated: bool,
    pub binary: bool,
}

struct Records {
    turn: TurnRow,
    row: Option<ReviewRow>,
    start: Option<Version>,
    finish: Option<Capture>,
    outputs: Vec<FileRow>,
    availability: Availability,
}

fn missing() -> ApiError {
    ApiError::NotFound("请从执行记录重新选择任务或文件".into())
}
fn unavailable() -> ApiError {
    ApiError::Conflict("请刷新交付记录查看当前版本".into())
}

async fn owned(state: &AppState, user: &str, id: &str) -> ApiResult<TurnRow> {
    if !state.config.review_for(user) {
        return Err(ApiError::Forbidden("管理员启用交付审阅后即可查看".into()));
    }
    let turn = db::turns::get_for_user(&state.db, id, user)
        .await?
        .ok_or_else(missing)?;
    if !db::conversations::exists(&state.db, &turn.conversation_id, user).await? {
        return Err(missing());
    }
    Ok(turn)
}
async fn link(state: &AppState, user: &str, id: Option<&str>) -> ApiResult<Option<ReviewLink>> {
    let Some(id) = id else { return Ok(None) };
    match owned(state, user, id).await {
        Ok(t) => Ok(Some(ReviewLink {
            turn_id: t.id,
            conversation_id: t.conversation_id,
        })),
        Err(ApiError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}
pub(crate) fn restricted(path: &str) -> bool {
    path.split('/').any(|name| {
        let lower = name.to_ascii_lowercase();
        lower.starts_with(".env")
            || matches!(
                lower.as_str(),
                ".ssh"
                    | ".aws"
                    | ".npmrc"
                    | ".netrc"
                    | ".git-credentials"
                    | "id_rsa"
                    | "id_ed25519"
                    | "credentials.json"
            )
            || [".pem", ".key", ".p12", ".pfx"]
                .iter()
                .any(|ext| lower.ends_with(ext))
    })
}
fn display(path: &str) -> String {
    super::redact::redact(path)
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(512)
        .collect()
}

pub(crate) fn chat_outputs(raw: Option<&str>) -> Option<Vec<ChatOutput>> {
    let changes: Vec<(usize, Change)> = serde_json::from_str(raw?).ok()?;
    let files: Vec<_> = changes
        .into_iter()
        .filter_map(|(index, item)| {
            let size = item.size?;
            if index >= MAX_FILES
                || size > DOWNLOAD_LIMIT
                || item.reason.is_some()
                || !matches!(item.kind.as_str(), "added" | "modified")
                || !valid_path(&item.path)
                || restricted(&item.path)
            {
                return None;
            }
            Some(ChatOutput {
                key: format!("change-{index}"),
                kind: item.kind,
                path: display(&item.path),
                size,
            })
        })
        .take(3)
        .collect();
    (!files.is_empty()).then_some(files)
}

impl Records {
    async fn load(state: &AppState, user: &str, id: &str) -> ApiResult<Self> {
        let turn = owned(state, user, id).await?;
        if !turn.status.is_terminal() {
            return Err(ApiError::Conflict("任务结束后可查看交付结果".into()));
        }
        let row = store::get(&state.db, user, id).await?;
        let scope = turn_scope(&turn);
        if row.as_ref().is_some_and(|r| r.scope != scope) {
            return Err(missing());
        }
        let start: Option<Version> = row
            .as_ref()
            .and_then(|r| r.start_json.as_deref())
            .and_then(|s| serde_json::from_str(s).ok());
        let finish: Option<Capture> = row
            .as_ref()
            .and_then(|r| r.finish_json.as_deref())
            .and_then(|s| serde_json::from_str(s).ok());
        let outputs = store::outputs(&state.db, user, id).await?;
        let availability = if start.is_some() || finish.is_some() {
            state
                .executor
                .review(Request::Status {
                    scope,
                    base: start.as_ref().map(|v| v.commit.clone()),
                    end: finish.as_ref().map(|c| c.version.commit.clone()),
                })
                .await
                .unwrap_or_default()
        } else {
            Availability::default()
        };
        Ok(Self {
            turn,
            row,
            start,
            finish,
            outputs,
            availability,
        })
    }
    fn change(&self, index: usize, item: &Change) -> ReviewFile {
        let unknown = item.reason.as_deref();
        let sensitive = restricted(&item.path) || !valid_path(&item.path);
        let present = item.size.is_some() && item.kind != "deleted";
        let readable = !sensitive && (unknown.is_none() || unknown == Some("baseline"));
        let can_download = self.availability.end
            && readable
            && present
            && item.size.is_some_and(|s| s <= DOWNLOAD_LIMIT);
        let small = item.size.unwrap_or_default() <= TEXT_LIMIT as u64;
        let can_diff = self.availability.base
            && self.availability.end
            && readable
            && unknown.is_none()
            && self.finish.as_ref().is_some_and(|s| s.compared)
            && matches!(item.kind.as_str(), "added" | "modified" | "deleted")
            && small
            && item.old_size.unwrap_or_default() <= TEXT_LIMIT as u64;
        let reason = if sensitive {
            Some("private")
        } else if unknown.is_some() {
            unknown
        } else if !self.availability.end {
            Some("end_missing")
        } else if !self.availability.base {
            Some("base_missing")
        } else if item.size.is_some_and(|s| s > DOWNLOAD_LIMIT) {
            Some("oversize")
        } else if !small || item.old_size.unwrap_or_default() > TEXT_LIMIT as u64 {
            Some("preview_limit")
        } else {
            None
        };
        ReviewFile {
            key: format!("change-{index}"),
            path: display(&item.path),
            kind: item.kind.clone(),
            reason: reason.map(str::to_string),
            size: item.size,
            old_size: item.old_size,
            can_preview: can_download && small,
            can_diff,
            can_download,
            can_select: can_download,
        }
    }
    async fn list(&self, state: &AppState) -> ApiResult<Vec<ReviewFile>> {
        let mut files = vec![];
        if let Some(end) = &self.finish {
            for (n, item) in end.changes.iter().take(MAX_FILES).enumerate() {
                files.push(self.change(n, item));
            }
        } else {
            for (n, path) in store::paths(&state.db, &self.turn.id)
                .await?
                .iter()
                .take(MAX_FILES)
                .enumerate()
            {
                files.push(ReviewFile {
                    key: format!("item-{n}"),
                    path: display(path),
                    kind: "unavailable".into(),
                    reason: Some("end_missing".into()),
                    size: None,
                    old_size: None,
                    can_diff: false,
                    can_preview: false,
                    can_download: false,
                    can_select: false,
                });
            }
        }
        for row in self.outputs.iter().take(100) {
            let available = attachment_path(state, &self.turn.user_id, row)
                .await
                .is_ok();
            files.push(ReviewFile {
                key: format!("file-{}", row.id),
                path: display(&row.name),
                kind: "attachment".into(),
                reason: (!available).then(|| "attachment_missing".to_owned()),
                size: row.size.try_into().ok(),
                old_size: None,
                can_diff: false,
                can_preview: available && row.size <= TEXT_LIMIT as i64,
                can_download: available,
                can_select: available,
            });
        }
        Ok(files)
    }
    fn can_decide(&self, files: &[ReviewFile]) -> bool {
        self.turn.status == TurnStatus::Completed
            && self.row.as_ref().is_some_and(|r| {
                r.finished_at.is_some()
                    && r.decision.is_none()
                    && (r.requested_at.is_none() || r.pending)
            })
            && (self.availability.end
                || files.iter().any(|f| f.can_select)
                || files.is_empty() && self.row.as_ref().is_some_and(|r| r.delivery_text.is_some()))
    }
    async fn get_blob(
        &self,
        state: &AppState,
        file: &ReviewFile,
        diff: bool,
    ) -> ApiResult<Content> {
        if (diff && !file.can_diff) || (!diff && !file.can_download) {
            return Err(unavailable());
        }
        let index = file
            .key
            .strip_prefix("change-")
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or_else(missing)?;
        let end = self.finish.as_ref().ok_or_else(unavailable)?;
        let change = end.changes.get(index).ok_or_else(missing)?;
        state
            .executor
            .review(Request::File {
                scope: turn_scope(&self.turn),
                base: self.start.as_ref().map(|v| v.commit.clone()),
                end: end.version.commit.clone(),
                path: change.path.clone(),
                diff,
            })
            .await
            .map_err(|_| unavailable())
    }
    async fn bytes(&self, state: &AppState, file: &ReviewFile) -> ApiResult<Vec<u8>> {
        if !file.can_download {
            return Err(unavailable());
        }
        if let Some(id) = file.key.strip_prefix("file-") {
            let row = self
                .outputs
                .iter()
                .find(|r| r.id == id)
                .ok_or_else(missing)?;
            let path = attachment_path(state, &self.turn.user_id, row).await?;
            let bytes = tokio::fs::read(path).await.map_err(|_| unavailable())?;
            use sha2::{Digest, Sha256};
            if format!("{:x}", Sha256::digest(&bytes)) != row.sha256 {
                return Err(unavailable());
            }
            return Ok(bytes);
        }
        let encoded = self
            .get_blob(state, file, false)
            .await?
            .bytes
            .ok_or_else(unavailable)?;
        let value = STANDARD.decode(encoded).map_err(|_| unavailable())?;
        if Some(value.len() as u64) != file.size || value.len() as u64 > DOWNLOAD_LIMIT {
            return Err(unavailable());
        }
        Ok(value)
    }
}
pub(crate) async fn attachment_path(
    state: &AppState,
    user: &str,
    row: &FileRow,
) -> ApiResult<std::path::PathBuf> {
    let root = tokio::fs::canonicalize(state.config.files_dir_for_user(user))
        .await
        .map_err(|_| unavailable())?;
    let path = tokio::fs::canonicalize(&row.path)
        .await
        .map_err(|_| unavailable())?;
    if !path.starts_with(&root) || row.user_id != user {
        return Err(unavailable());
    }
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|_| unavailable())?;
    if !meta.is_file() || meta.len() as i64 != row.size || meta.len() > 50 * 1024 * 1024 {
        return Err(unavailable());
    }
    Ok(path)
}

pub async fn page(state: &AppState, user: &str, id: &str) -> ApiResult<TaskReview> {
    let records = Records::load(state, user, id).await?;
    let files = records.list(state).await?;
    let row = records.row.as_ref();
    let start = records.start.as_ref();
    let finish = records.finish.as_ref();
    let availability = &records.availability;
    let mut checks = store::checks(&state.db, id).await?;
    let parent = store::parent(&state.db, user, id).await?;
    let partial = records.turn.status != TurnStatus::Completed
        || checks.len() > 100
        || records.outputs.len() > 100
        || !availability.base
        || !availability.end
        || start.is_some_and(|v| v.coverage.partial || !v.coverage.omitted.is_empty())
        || finish.is_none_or(|s| {
            s.truncated
                || !s.compared
                || s.version.coverage.partial
                || !s.version.coverage.omitted.is_empty()
        })
        || files.iter().any(|f| f.reason.is_some());
    let verification =
        if row.is_none() || row.is_some_and(|r| r.finished_at.is_none()) && checks.is_empty() {
            "missing"
        } else {
            evidence::verification(
                &mut checks,
                finish.map(|c| &c.version),
                availability.current == Some(false),
            )
        };
    checks.truncate(100);
    Ok(TaskReview {
        turn_id: id.into(),
        requested_at: row.and_then(|r| r.requested_at.clone()),
        signoff_version: row.and_then(|r| r.signoff_version.clone()),
        withdrawn_at: row.and_then(|r| r.withdrawn_at.clone()),
        invalidated_at: row.and_then(|r| r.invalidated_at.clone()),
        delivery_text: row.and_then(|r| r.delivery_text.clone()),
        pending: row.is_some_and(|r| r.pending),
        workspace_subdir: records.turn.workspace_subdir.clone(),
        shared: records.turn.workspace_subdir.is_none(),
        started_at: row.map(|r| r.started_at.clone()),
        finished_at: row.and_then(|r| r.finished_at.clone()),
        baseline: start.map(|s| s.commit.clone()),
        end: finish.map(|s| s.version.commit.clone()),
        version: finish.map(|s| s.version.tree.clone()),
        base_available: availability.base,
        end_available: availability.end,
        current: availability.current,
        partial,
        verification: verification.into(),
        checks,
        can_decide: records.can_decide(&files),
        files,
        decision: row.and_then(|r| r.decision.clone()),
        decided_at: row.and_then(|r| r.decided_at.clone()),
        revision: link(state, user, row.and_then(|r| r.revision_id.as_deref())).await?,
        parent: link(state, user, parent.as_deref()).await?,
    })
}
pub async fn download(
    state: &AppState,
    user: &str,
    id: &str,
    key: &str,
) -> ApiResult<(String, Vec<u8>)> {
    let records = Records::load(state, user, id).await?;
    let files = records.list(state).await?;
    let file = files.iter().find(|f| f.key == key).ok_or_else(missing)?;
    let bytes = records.bytes(state, file).await?;
    Ok((
        file.path.rsplit('/').next().unwrap_or("result").to_owned(),
        bytes,
    ))
}
pub async fn text(
    state: &AppState,
    user: &str,
    id: &str,
    key: &str,
    diff: bool,
) -> ApiResult<ReviewText> {
    let records = Records::load(state, user, id).await?;
    let files = records.list(state).await?;
    let file = files.iter().find(|f| f.key == key).ok_or_else(missing)?;
    if diff {
        let data = records.get_blob(state, file, true).await?;
        let text = data.diff.ok_or_else(unavailable)?;
        Ok(ReviewText {
            text: super::redact::redact(&text),
            binary: data.binary,
            truncated: data.truncated,
        })
    } else {
        if !file.can_preview {
            return Err(unavailable());
        }
        let bytes = records.bytes(state, file).await?;
        let binary = bytes.contains(&0) || std::str::from_utf8(&bytes).is_err();
        let text = if binary {
            String::new()
        } else {
            super::redact::redact(&String::from_utf8_lossy(&bytes))
        };
        Ok(ReviewText {
            text,
            binary,
            truncated: false,
        })
    }
}

#[cfg(test)]
mod chat_output_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn download_shortcuts_are_bounded_and_keep_original_snapshot_keys() {
        let entries = [
            ("private/credentials.json", 30),
            ("../unrelated.txt", 2),
            ("large.csv", DOWNLOAD_LIMIT + 1),
            ("assets/key.pem", 9),
            ("报告.pdf", 304),
            ("本周/汇总.csv", 912),
            ("附件.txt", 0),
            ("明细.csv", 45),
        ];
        let rows: Vec<_> = entries
            .iter()
            .enumerate()
            .map(|(i, (name, size))| json!([i,{"path":name,"kind":"modified","size":size}]))
            .collect();
        let files = chat_outputs(Some(&json!(rows).to_string())).unwrap();
        assert_eq!(
            files
                .iter()
                .map(|f| (&*f.key, &*f.path))
                .collect::<Vec<_>>(),
            [
                ("change-4", "报告.pdf"),
                ("change-5", "本周/汇总.csv"),
                ("change-6", "附件.txt")
            ]
        );
        assert!(chat_outputs(None).is_none());
        assert!(chat_outputs(Some("broken")).is_none());
        assert!(
            chat_outputs(Some(
                r#"[[0,{"kind":"deleted","path":"gone.docx","size":4}]]"#
            ))
            .is_none()
        );
    }
}
