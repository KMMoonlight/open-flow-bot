use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::json;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::skills::SkillStore;
use crate::state::AppState;

const STALE_AFTER_DAYS: i64 = 14;
const ARCHIVE_AFTER_DAYS: i64 = 30;

#[derive(Deserialize)]
pub struct SkillUpsert {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub content: String,
    /// Omit to preserve the existing value on update.
    pub pinned: Option<bool>,
}

pub async fn list(State(state): State<AppState>, device: Device) -> Json<Vec<SkillSummary>> {
    let store = SkillStore::new(state.config.skills_dir_for_user(&device.user_id));
    let skills: Vec<SkillSummary> = store
        .list()
        .into_iter()
        .map(|skill| SkillSummary {
            name: skill.name,
            description: skill.description,
            updated_at: skill.updated_at,
            pinned: skill.pinned,
        })
        .collect();
    Json(skills)
}

/// 技能列表项（不含正文）。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SkillSummary {
    pub name: String,
    pub description: String,
    pub updated_at: String,
    pub pinned: bool,
}

/// 技能详情。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SkillDetail {
    pub name: String,
    pub description: String,
    pub content: String,
    /// 技能文件在用户目录下的相对路径。
    pub path: String,
    pub updated_at: String,
    pub pinned: bool,
}

/// 技能仓库里的一条（带使用统计与清理建议）。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SkillReport {
    pub name: String,
    pub description: String,
    pub updated_at: String,
    pub age_days: i64,
    pub pinned: bool,
    pub referenced_by_jobs: i64,
    pub use_count: i64,
    pub last_used_at: Option<String>,
    pub stale: bool,
    /// `keep` / `review` / `archive`。
    pub suggested_action: String,
}

/// 技能整理报告。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct CuratorReport {
    pub skills: Vec<SkillReport>,
    pub stale_after_days: i64,
    pub archive_after_days: i64,
}

pub async fn get(
    State(state): State<AppState>,
    Path(name): Path<String>,
    device: Device,
) -> ApiResult<Json<SkillDetail>> {
    let store = SkillStore::new(state.config.skills_dir_for_user(&device.user_id));
    let skill = store
        .get(&name)
        .ok_or_else(|| ApiError::NotFound("skill not found".into()))?;
    Ok(Json(SkillDetail {
        name: skill.name,
        description: skill.description,
        content: skill.content,
        path: skill.path,
        updated_at: skill.updated_at,
        pinned: skill.pinned,
    }))
}

pub async fn upsert(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<SkillUpsert>,
) -> ApiResult<(axum::http::StatusCode, Json<SkillDetail>)> {
    let store = SkillStore::new(state.config.skills_dir_for_user(&device.user_id));
    let skill = store
        .upsert(&body.name, &body.description, &body.content, body.pinned)
        .map_err(ApiError::BadRequest)?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "skill.upserted",
        Some(&skill.name),
        json!({"description": skill.description}),
    )
    .await;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(SkillDetail {
            name: skill.name,
            description: skill.description,
            content: skill.content,
            path: skill.path,
            updated_at: skill.updated_at,
            pinned: skill.pinned,
        }),
    ))
}

async fn job_skill_references(
    state: &AppState,
    user_id: &str,
) -> Result<std::collections::HashMap<String, i64>, ApiError> {
    let rows = crate::db::skills::job_skill_lists(&state.db, user_id).await?;
    let mut counts = std::collections::HashMap::new();
    for raw in rows {
        let skills: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
        for skill in skills {
            *counts.entry(skill).or_insert(0) += 1;
        }
    }
    Ok(counts)
}

fn epoch_from_iso(value: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|time| time.timestamp())
        .unwrap_or(0)
}

pub async fn curator(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<CuratorReport>> {
    let store = SkillStore::new(state.config.skills_dir_for_user(&device.user_id));
    let references = job_skill_references(&state, &device.user_id).await?;
    let usage_rows = crate::db::skills::usage_rows(&state.db, &device.user_id).await?;
    let usage: std::collections::HashMap<String, (i64, String)> = usage_rows
        .into_iter()
        .map(|(skill, count, last_used)| (skill, (count, last_used)))
        .collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let skills: Vec<SkillReport> = store
        .list()
        .into_iter()
        .map(|skill| {
            let updated = epoch_from_iso(&skill.updated_at);
            let (use_count, last_used_at) = usage
                .get(&skill.name)
                .cloned()
                .unwrap_or((0, String::new()));
            let last_used = epoch_from_iso(&last_used_at);
            // A skill that was loaded yesterday is active even if the file
            // itself has not been edited for months.
            let last_activity = updated.max(last_used);
            let age_days = if last_activity > 0 {
                (now - last_activity).max(0) / 86_400
            } else {
                0
            };
            let referenced_by_jobs = references.get(&skill.name).copied().unwrap_or(0);
            let stale = !skill.pinned && referenced_by_jobs == 0 && age_days >= STALE_AFTER_DAYS;
            let suggested_action = if skill.pinned || referenced_by_jobs > 0 {
                "keep"
            } else if age_days >= ARCHIVE_AFTER_DAYS {
                "archive"
            } else if stale {
                "review"
            } else {
                "keep"
            };
            SkillReport {
                name: skill.name,
                description: skill.description,
                updated_at: skill.updated_at,
                age_days,
                pinned: skill.pinned,
                referenced_by_jobs,
                use_count,
                last_used_at: if last_used_at.is_empty() {
                    None
                } else {
                    Some(last_used_at)
                },
                stale,
                suggested_action: suggested_action.to_string(),
            }
        })
        .collect();
    Ok(Json(CuratorReport {
        skills,
        stale_after_days: STALE_AFTER_DAYS,
        archive_after_days: ARCHIVE_AFTER_DAYS,
    }))
}

pub async fn archive(
    State(state): State<AppState>,
    Path(name): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let store = SkillStore::new(state.config.skills_dir_for_user(&device.user_id));
    let skill = store
        .get(&name)
        .ok_or_else(|| ApiError::NotFound("skill not found".into()))?;
    if skill.pinned {
        return Err(ApiError::Conflict(
            "pinned skills cannot be archived".into(),
        ));
    }
    let references = job_skill_references(&state, &device.user_id).await?;
    if references.get(&skill.name).copied().unwrap_or(0) > 0 {
        return Err(ApiError::Conflict(
            "skill is referenced by a job; detach it first".into(),
        ));
    }
    if !store.archive(&name).map_err(ApiError::BadRequest)? {
        return Err(ApiError::NotFound("skill not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "skill.archived",
        Some(&name),
        json!({}),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn delete(
    State(state): State<AppState>,
    Path(name): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let store = SkillStore::new(state.config.skills_dir_for_user(&device.user_id));
    let deleted = store.delete(&name).map_err(ApiError::BadRequest)?;
    if !deleted {
        return Err(ApiError::NotFound("skill not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "skill.deleted",
        Some(&name),
        json!({}),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
