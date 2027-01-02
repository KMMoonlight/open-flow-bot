use crate::{
    auth::Device,
    db::library::{self, SkillInstallation},
    error::ApiResult,
    state::AppState,
};
use axum::{Json, extract::State};

#[derive(serde::Serialize, ts_rs::TS)]
pub struct SkillLibrary {
    pub entries: Vec<SkillInstallation>,
}

pub async fn list(State(s): State<AppState>, d: Device) -> ApiResult<Json<SkillLibrary>> {
    let mut tx = s.db.begin().await?;
    let entries = library::list(&mut tx, &d.user_id).await?;
    tx.commit().await?;
    Ok(Json(SkillLibrary { entries }))
}
