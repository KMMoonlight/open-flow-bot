use crate::{
    agent::{providers::RequestOptions, types::Message},
    auth::{Admin, Device},
    db::account_limits::inference as ledger,
    error::{ApiError, ApiResult},
    services::{
        model_budget::{self, Policy},
        model_choices::{self, ModelOption},
        tokens,
    },
    state::AppState,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State, rejection::JsonRejection},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub use ledger::recover;
mod stream;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/inference/models", get(models))
        .route(
            "/v1/inference/requests",
            post(infer).layer(DefaultBodyLimit::max(24 * 1024 * 1024)),
        )
        .route("/v1/inference/requests/{id}", get(status))
        .route("/v1/inference/requests/{id}/cancel", post(cancel))
        .route("/v1/inference/unresolved", get(unresolved))
        .route("/v1/inference/settle", post(settle))
}

fn policy() -> ApiResult<Policy> {
    Policy::read().map_err(|_| ApiError::ServiceUnavailable("请管理员核对模型额度配置".into()))
}

fn max_output(option: &ModelOption, policy: Policy) -> u32 {
    let cap = policy.max_output.clamp(1, 1_000_000);
    option
        .max_output_tokens
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(cap)
        .clamp(1, cap)
}

async fn authorized_menu(
    state: &AppState,
    db: &mut sqlx::SqliteConnection,
    user: &str,
) -> ApiResult<model_choices::ModelMenu> {
    let mut menu = model_choices::menu(state, db, user, "", None).await?;
    let profiles = crate::db::model_profiles::list(&mut *db).await?;
    let providers = &state.runtime.providers;
    menu.options.retain(|option| {
        let name = &option.provider;
        let model = &option.model;
        let catalog = providers.catalog(name);
        catalog.models.iter().any(|entry| entry.id == *model)
            || (!catalog.current
                && (providers.default_model(name).as_ref() == Some(model)
                    || profiles
                        .iter()
                        .any(|p| p.provider == *name && p.model == *model)))
    });
    menu.follow = menu.follow.filter(|f| {
        menu.options
            .iter()
            .any(|o| o.provider == f.provider && o.model == f.model)
    });
    menu.allow_manual = false;
    Ok(menu)
}

#[derive(Serialize)]
struct InferenceOption {
    model_id: String,
    #[serde(flatten)]
    option: ModelOption,
}

#[derive(Serialize)]
struct InferenceModels {
    protocol: u8,
    price_version: String,
    input_micros_per_ktok: i64,
    output_micros_per_ktok: i64,
    follow: Option<model_choices::ModelChoice>,
    options: Vec<InferenceOption>,
    allow_manual: bool,
    selected: Option<model_choices::ModelChoice>,
    daily_tokens: i64,
    used_tokens: i64,
    daily_micros: i64,
    used_micros: i64,
    dynamic_items: Vec<String>,
}

async fn models(State(state): State<AppState>, device: Device) -> ApiResult<Json<InferenceModels>> {
    state.runtime.providers.refresh_models(false).await;
    let mut db = state.db.acquire().await?;
    let menu = authorized_menu(&state, &mut db, &device.user_id).await?;
    let policy = policy()?;
    let options = menu
        .options
        .into_iter()
        .map(|mut option| {
            option.max_output_tokens = Some(i64::from(max_output(&option, policy)));
            InferenceOption {
                model_id: format!("{}/{}", option.provider, option.model),
                option,
            }
        })
        .collect();
    Ok(Json(InferenceModels {
        protocol: 1,
        price_version: format!("{}:{}", policy.input, policy.output),
        input_micros_per_ktok: policy.input,
        output_micros_per_ktok: policy.output,
        follow: menu.follow,
        options,
        allow_manual: menu.allow_manual,
        selected: menu.selected,
        daily_tokens: menu.daily_tokens,
        used_tokens: menu.used_tokens,
        daily_micros: menu.daily_micros,
        used_micros: menu.used_micros,
        dynamic_items: menu.dynamic_items,
    }))
}

#[derive(Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Purpose {
    #[default]
    Interactive,
    Group,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: u32,
    request_id: String,
    model_id: String,
    #[serde(default)]
    purpose: Purpose,
    messages: Vec<Message>,
    #[serde(default)]
    tools: Vec<Value>,
    #[serde(default)]
    options: RequestOptions,
    assignment_id: Option<String>,
    lease_version: Option<i64>,
}

fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

impl Request {
    fn validate(&self) -> ApiResult<()> {
        if self.protocol != 1 {
            return Err(ApiError::Conflict("请更新客户端并使用推理协议 1".into()));
        }
        if !valid_id(&self.request_id) || self.messages.is_empty() || self.model_id.is_empty() {
            return Err("请提供有效的请求编号、模型和消息".into());
        }
        if self.messages.len() > 2048 || self.tools.len() > 256 {
            return Err(ApiError::PayloadTooLarge("请减少消息或工具数量".into()));
        }
        let group = self.purpose == Purpose::Group;
        if group {
            if !self.tools.is_empty()
                || self.messages.iter().any(|m| {
                    m.role == "tool" || !m.tool_calls.is_empty() || m.tool_call_id.is_some()
                })
            {
                return Err(ApiError::Forbidden("群助手仅支持无工具回复".into()));
            }
            if self.assignment_id.as_ref().is_none_or(|v| v.is_empty())
                || self.lease_version.is_none_or(|v| v <= 0)
            {
                return Err(ApiError::Forbidden("请先领取本次群指派".into()));
            }
        } else if self.assignment_id.is_some() || self.lease_version.is_some() {
            return Err("群指派需使用群回复入口".into());
        }
        let mut names = HashSet::new();
        for tool in &self.tools {
            let name = tool["function"]["name"].as_str().unwrap_or_default();
            if tool["type"] != "function"
                || !valid_id(name)
                || !names.insert(name)
                || !tool["function"]["parameters"].is_object()
            {
                return Err("请检查工具名称和参数定义".into());
            }
        }
        let mut images = 0;
        for m in &self.messages {
            if !matches!(m.role.as_str(), "system" | "user" | "assistant" | "tool")
                || (m.role == "tool") != m.tool_call_id.is_some()
                || (!m.tool_calls.is_empty() && m.role != "assistant")
            {
                return Err("请检查消息角色与工具调用编号".into());
            }
            images += m.images.len();
            if images > 32 {
                return Err(ApiError::PayloadTooLarge("每次最多发送 32 张图片".into()));
            }
            for image in &m.images {
                if !matches!(
                    image.mime.as_str(),
                    "image/jpeg" | "image/png" | "image/webp" | "image/gif"
                ) || image.data_base64.is_empty()
                    || BASE64_STANDARD.decode(&image.data_base64).is_err()
                {
                    return Err("请提供有效的内嵌图片数据".into());
                }
            }
        }
        Ok(())
    }
}

async fn infer(
    State(state): State<AppState>,
    device: Device,
    body: Result<Json<Request>, JsonRejection>,
) -> ApiResult<Response> {
    let Json(mut req) = body.map_err(|e| {
        if e.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::PayloadTooLarge("请缩减请求内容后重试".into())
        } else {
            ApiError::BadRequest("请检查推理请求格式".into())
        }
    })?;
    req.validate()?;
    let hash = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&req).map_err(ApiError::internal)?)
    );
    let input = model_budget::input_bound(&req.messages, &req.tools)?;
    let estimate = tokens::estimate_messages(&req.messages)
        + tokens::estimate(&serde_json::to_string(&req.tools).map_err(ApiError::internal)?);
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    if let Some(row) = ledger::receipt(&mut tx, &device.user_id, &req.request_id).await? {
        if row.device_id != device.id || row.request_hash != hash {
            return Err(ApiError::Conflict("请求编号已使用，请核对原请求".into()));
        }
        return Ok(Json(row).into_response());
    }
    ledger::allowed(&mut tx, &device, state.config.max_concurrent_turns_per_user).await?;
    let menu = authorized_menu(&state, &mut tx, &device.user_id).await?;
    let option = menu
        .options
        .iter()
        .find(|v| req.model_id == format!("{}/{}", v.provider, v.model))
        .ok_or_else(|| ApiError::Forbidden("请从已授权的模型中选择".into()))?;
    if option.supports_tools == Some(false) && !req.tools.is_empty()
        || option.supports_images == Some(false)
            && req.messages.iter().any(|m| !m.images.is_empty())
        || req
            .options
            .reasoning_effort
            .as_ref()
            .is_some_and(|v| !option.efforts.contains(v))
    {
        return Err(ApiError::Conflict(
            "所选模型能力已变化，请刷新模型列表".into(),
        ));
    }
    let policy = policy()?;
    let cap = max_output(option, policy);
    let output = req.options.max_output_tokens.unwrap_or(cap);
    if output == 0
        || output > cap
        || option
            .context_window
            .is_some_and(|window| estimate + output as i64 > window)
    {
        return Err(ApiError::PayloadTooLarge(
            "请缩短上下文或降低输出上限".into(),
        ));
    }
    if menu.daily_tokens > 0
        && menu.used_tokens.saturating_add(input + output as i64) > menu.daily_tokens
    {
        return Err(ApiError::TooManyRequests(
            "本次请求超过今日可用额度，请缩短上下文或降低输出上限".into(),
        ));
    }
    req.options.max_output_tokens = Some(output);
    req.options.validated_effort = req.options.reasoning_effort.is_some();
    req.options.adaptive = state
        .runtime
        .providers
        .capabilities(&option.provider, &option.model)
        .adaptive;
    if let (Some(assignment), Some(version)) = (&req.assignment_id, req.lease_version) {
        crate::services::teams::shared_writable(&state, &device.user_id)?;
        super::shared_teams::bind_inference(
            &mut tx,
            &device,
            assignment,
            version,
            &req.request_id,
            &req.messages,
        )
        .await?;
    }
    let provider = state
        .runtime
        .providers
        .exact(&option.provider)
        .ok_or_else(|| ApiError::Conflict("请刷新模型列表".into()))?;
    let charge = ledger::reserve(
        &mut tx,
        ledger::Reservation {
            device: &device,
            request_id: &req.request_id,
            request_hash: &hash,
            model_id: &req.model_id,
            provider: &option.provider,
            model: &option.model,
            assignment_id: req.assignment_id.as_deref(),
            lease_version: req.lease_version,
            policy,
            input_bound: input,
            output_bound: output.into(),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(stream::start(
        req,
        stream::Job {
            db: state.db,
            provider,
            model: option.model.clone(),
            is_mock: option.provider == "mock",
            policy,
            charge,
            estimate,
        },
    ))
}

async fn owned(
    state: &AppState,
    device: &Device,
    id: &str,
    cancel: bool,
) -> ApiResult<Json<ledger::Receipt>> {
    let mut db = state.db.acquire().await?;
    if cancel {
        ledger::cancel(&mut db, device, id).await?
    }
    let row = ledger::receipt(&mut db, &device.user_id, id)
        .await?
        .filter(|row| row.device_id == device.id)
        .ok_or_else(|| ApiError::NotFound("找不到本机推理记录".into()))?;
    Ok(Json(row))
}

async fn status(
    State(state): State<AppState>,
    device: Device,
    Path(id): Path<String>,
) -> ApiResult<Json<ledger::Receipt>> {
    owned(&state, &device, &id, false).await
}

async fn cancel(
    State(state): State<AppState>,
    device: Device,
    Path(id): Path<String>,
) -> ApiResult<Json<ledger::Receipt>> {
    owned(&state, &device, &id, true).await
}

async fn unresolved(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<Vec<ledger::Receipt>>> {
    Ok(Json(ledger::unresolved(&state.db).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Adjustment {
    user_id: String,
    request_id: String,
    input_tokens: i64,
    output_tokens: i64,
}

async fn settle(
    State(state): State<AppState>,
    Admin(admin): Admin,
    Json(a): Json<Adjustment>,
) -> ApiResult<Json<ledger::Receipt>> {
    if !(0..=100_000_000).contains(&a.input_tokens) || !(0..=100_000_000).contains(&a.output_tokens)
    {
        return Err("请提供有效的上游计量结果".into());
    }
    Ok(Json(
        ledger::adjust(
            &state.db,
            &admin,
            &a.user_id,
            &a.request_id,
            a.input_tokens,
            a.output_tokens,
        )
        .await?,
    ))
}
