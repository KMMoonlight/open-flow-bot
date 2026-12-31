use crate::{
    auth::Device,
    db::library::SkillInstallation,
    error::ApiResult,
    services::library::{self, SkillChange, SkillDraft, SkillInputs, SkillLibrary, SkillOutput},
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, State},
};
pub async fn list(State(s): State<AppState>, d: Device) -> ApiResult<Json<SkillLibrary>> {
    Ok(Json(library::list(&s, &d.user_id).await?))
}
pub async fn create(
    State(s): State<AppState>,
    d: Device,
    Json(input): Json<SkillDraft>,
) -> ApiResult<Json<SkillInstallation>> {
    Ok(Json(library::create(&s, &d, input).await?))
}
pub async fn change(
    State(s): State<AppState>,
    d: Device,
    Path(id): Path<String>,
    Json(input): Json<SkillChange>,
) -> ApiResult<Json<SkillInstallation>> {
    Ok(Json(library::change(&s, &d, &id, input).await?))
}
pub async fn run(
    State(s): State<AppState>,
    d: Device,
    Path(id): Path<String>,
    Json(input): Json<SkillInputs>,
) -> ApiResult<Json<SkillOutput>> {
    Ok(Json(library::run(&s, &d, &id, input).await?))
}
