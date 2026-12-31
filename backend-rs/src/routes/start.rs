use crate::{
    agent::turn::TurnPlan,
    auth::Device,
    error::{ApiError, ApiResult},
    services::{settings, users},
    state::AppState,
};
use axum::{
    Json,
    extract::{Query, State},
};

#[derive(serde::Deserialize)]
pub struct StartQuery {
    bot_id: Option<String>,
    #[serde(default)]
    files: bool,
}

#[derive(serde::Serialize, ts_rs::TS)]
pub struct StartView {
    pub provider: String,
    pub model: Option<String>,
    pub ready: bool,
    pub standard: bool,
    pub can_browse: bool,
    pub files: Vec<String>,
}

pub async fn start(
    State(s): State<AppState>,
    d: Device,
    Query(q): Query<StartQuery>,
) -> ApiResult<Json<StartView>> {
    let u = &d.user_id;
    let bot = match q.bot_id {
        Some(id) => Some(id),
        None => users::default_bot(&s.db, u).await?,
    };
    let layers = settings::load_layers(&s.db, u, bot.as_deref().unwrap_or_default()).await?;
    if bot.is_some()
        && !layers
            .bot
            .as_ref()
            .is_some_and(|b| b.user_id == *u && b.archived_at.is_none())
    {
        return Err(ApiError::NotFound("请选择可用助手".into()));
    }
    let (provider, model) = TurnPlan::bot_route(&s.runtime, &layers, None, None);
    let ready = model.is_some() && s.runtime.providers.is_available(&provider);
    let merged = &layers.merged;
    let can_browse = ["list_dir", "read_file"].iter().all(|name| {
        (merged.allowed_tools.is_empty() || merged.allowed_tools.iter().any(|t| t == name))
            && !merged.disabled_tools.iter().any(|t| t == name)
    });
    let files = if q.files {
        if !can_browse {
            return Err(ApiError::Forbidden("请选择已授权读取工作区的助手".into()));
        }
        let data =
            s.executor.list(u, ".").await.map_err(|_| {
                ApiError::ServiceUnavailable("工作区正在连接，可先添加本机文件".into())
            })?;
        data["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| e["type"] == "file")
            .filter_map(|e| e["name"].as_str())
            .filter(|name| {
                !name.starts_with('.')
                    && name.len() <= 240
                    && !name
                        .chars()
                        .any(|ch| ch.is_control() || matches!(ch, '"' | '/' | '\\' | '@' | ':'))
            })
            .take(100)
            .map(String::from)
            .collect()
    } else {
        vec![]
    };
    Ok(Json(StartView {
        provider,
        model,
        ready,
        standard: s.config.chat_standard,
        can_browse,
        files,
    }))
}
