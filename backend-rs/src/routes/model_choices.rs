use crate::{
    auth::Device,
    db::{model_choices as store, queue},
    error::{ApiError, ApiResult},
    services::model_choices::{self, ModelChoice, ModelMenu},
    state::AppState,
};
use axum::{
    Json,
    extract::{Query, State},
};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Scope {
    pub conversation_id: Option<String>,
    pub bot_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Select {
    pub conversation_id: String,
    pub choice: Option<ModelChoice>,
}

pub async fn list(
    State(s): State<AppState>,
    d: Device,
    Query(q): Query<Scope>,
) -> ApiResult<Json<ModelMenu>> {
    s.providers.refresh_models(false).await;
    let user = &d.user_id;
    let mut conn = s.db.begin().await?;
    let bot = if s.is_gateway() {
        if q.conversation_id.is_some() || q.bot_id.is_some() {
            return Err(ApiError::BadRequest("请在本机选择对话模型".into()));
        }
        String::new()
    } else if let Some(id) = q.conversation_id.as_deref() {
        queue::context(&mut conn, user, id)
            .await?
            .filter(|c| c.available)
            .ok_or_else(|| ApiError::NotFound("请选择可用对话".into()))?
            .bot_id
    } else if let Some(id) = q.bot_id {
        id
    } else {
        crate::db::bots::default_bot(&s.db, user)
            .await?
            .unwrap_or_default()
    };
    let menu = model_choices::menu(&s, &mut conn, user, &bot, q.conversation_id.as_deref()).await?;
    conn.commit().await?;
    Ok(Json(menu))
}

pub async fn select(
    State(s): State<AppState>,
    d: Device,
    Json(b): Json<Select>,
) -> ApiResult<Json<ModelMenu>> {
    s.providers.refresh_models(false).await;
    let mut db = s.db.begin_with("BEGIN IMMEDIATE").await?;
    let id = &b.conversation_id;
    let ctx = queue::context(&mut db, &d.user_id, id)
        .await?
        .filter(|c| c.available)
        .ok_or_else(|| ApiError::NotFound("请选择可用对话".into()))?;
    let mut menu = model_choices::menu(&s, &mut db, &d.user_id, &ctx.bot_id, Some(id)).await?;
    if b.choice.as_ref().is_some_and(|c| !menu.check(c)) {
        return Err(ApiError::Conflict("请从可用模型中重新选择".into()));
    }
    store::set(&mut db, id, b.choice.as_ref()).await?;
    menu.selected = b.choice;
    db.commit().await?;
    Ok(Json(menu))
}

pub async fn effects(State(s): State<AppState>, d: Device) -> ApiResult<Json<store::ModelEffects>> {
    Ok(Json(store::effects(&s.db, &d.user_id).await?))
}
