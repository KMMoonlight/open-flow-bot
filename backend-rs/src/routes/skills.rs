use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::skills::SkillStore;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct SkillUpsert {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub content: String,
}

pub async fn list(State(state): State<AppState>, _device: Device) -> Json<Value> {
    let store = SkillStore::new(state.config.skills_dir());
    let skills: Vec<Value> = store
        .list()
        .into_iter()
        .map(|skill| {
            json!({
                "name": skill.name,
                "description": skill.description,
                "updated_at": skill.updated_at,
            })
        })
        .collect();
    Json(Value::Array(skills))
}

pub async fn get(
    State(state): State<AppState>,
    Path(name): Path<String>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    let store = SkillStore::new(state.config.skills_dir());
    let skill = store
        .get(&name)
        .ok_or_else(|| ApiError::NotFound("skill not found".into()))?;
    Ok(Json(json!({
        "name": skill.name,
        "description": skill.description,
        "content": skill.content,
        "path": skill.path,
        "updated_at": skill.updated_at,
    })))
}

pub async fn upsert(
    State(state): State<AppState>,
    _device: Device,
    Json(body): Json<SkillUpsert>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    let store = SkillStore::new(state.config.skills_dir());
    let skill = store
        .upsert(&body.name, &body.description, &body.content)
        .map_err(ApiError::BadRequest)?;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(json!({
            "name": skill.name,
            "description": skill.description,
            "updated_at": skill.updated_at,
        })),
    ))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(name): Path<String>,
    _device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let store = SkillStore::new(state.config.skills_dir());
    let deleted = store.delete(&name).map_err(ApiError::BadRequest)?;
    if !deleted {
        return Err(ApiError::NotFound("skill not found".into()));
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}
