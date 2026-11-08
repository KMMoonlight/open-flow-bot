//! 一次 turn 的"开跑前"准备。
//!
//! 这里回答四个问题，答案全部来自设置 / 配置 / 模型画像，不再掺杂循环逻辑：
//!
//! 1. 用哪个 provider、哪个模型、上下文预算多大（`provider` / `model` /
//!    `max_context_tokens` / `supports_images`）；
//! 2. 审批怎么走（`approval`）；
//! 3. 这一轮允许花多少（`max_steps` / `max_turn_tokens` / 单价）、日预算是否已经
//!    超了；
//! 4. 送进 prompt 的附加材料（`memory_vector` / `context_files` / `hook_context`）。
//!
//! 准备阶段的失败一律"落库 + 结束"，不向上抛错：调用方拿到 `None` 直接
//! `return Ok(())`。这与改造前的行为一致——`fail()` 已经写过失败消息与终态，
//! 再抛错只会让 `run_turn` 记一条重复的错误日志。

use anyhow::Result;
use chrono::Utc;
use serde_json::{Value, json};

use crate::agent::runtime::{AgentRuntime, turn_scope};
use crate::db::models::TurnRow;
use crate::services::hooks;
use crate::services::model_profiles;
use crate::services::settings::{ApprovalMode, UserSettings};

/// 一轮的审批策略。
pub(crate) struct ApprovalPolicy {
    pub enabled: bool,
    pub mode: ApprovalMode,
    pub always_allow: Vec<String>,
    pub allowed_tools: Vec<String>,
    pub disabled_tools: Vec<String>,
}

/// 准备阶段的产物。字段都是循环体直接要用的值，不再二次解释。
pub(crate) struct TurnPlan {
    pub settings: UserSettings,
    pub provider: String,
    pub model: String,
    pub max_context_tokens: i64,
    pub max_steps: usize,
    pub approval: ApprovalPolicy,
    pub max_turn_tokens: i64,
    /// 单价（美元 / 百万 token），用于本轮的用量记账。
    pub input_price: f64,
    pub output_price: f64,
    pub supports_images: bool,
    /// 主模型画像。provider fallback 时用来判断"换成备用 provider 后是否仍需
    /// 收紧上下文"，所以必须带出去。
    pub model_profile: Option<model_profiles::Profile>,
    /// bot 级的上下文上限（`bots.settings_json.max_context_tokens`），用于 fallback
    /// 时重新计算裁剪预算。
    pub bot_context_tokens: Option<i64>,
    pub memory_vector: Option<Vec<f32>>,
    pub context_files: String,
    /// 本轮最近一条落库用户消息。循环体的 `post_llm_call` 钩子要用。
    pub user_message: String,
    /// `pre_llm_call` 钩子拼出来的追加上下文。
    pub hook_context: String,
}

impl TurnPlan {
    /// `None` 表示准备阶段已经失败并把失败落库（`fail()` 写过消息与终态），
    /// 调用方直接结束这一轮。
    pub(crate) async fn prepare(runtime: &AgentRuntime, turn: &TurnRow) -> Result<Option<Self>> {
        // 四层设置一次取齐：`bot_json` 的解析只在 settings 层发生。
        let layers =
            crate::services::settings::load_layers(&runtime.db, &turn.user_id, &turn.bot_id)
                .await?;
        let mut settings = layers.merged.clone();
        let bot_settings = layers.bot_json.clone();
        let bot = layers.bot.clone();
        // `model` 的优先级：逐轮覆盖 > bot 的 settings_json > bots.model 列 >
        // 用户设置。bot 的 settings_json 会被原样合并进设置，因此这里要在合并
        // 之前先取到它。
        let configured_model = turn
            .model_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .or_else(|| {
                bot_settings
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| bot.as_ref().and_then(|bot| bot.model.clone()))
                    .or_else(|| settings.raw("model").map(str::to_string))
            });
        // A bot-level context budget is a tighter, per-bot cap even when the
        // selected model has its own context profile.
        let bot_context_tokens =
            bot_settings
                .get("max_context_tokens")
                .and_then(|value| match value {
                    Value::Number(number) => number.as_i64(),
                    Value::String(value) => value.parse().ok(),
                    _ => None,
                });
        // OpenAI-compatible turns may pin a provider/model per request; the
        // override also steers auxiliary calls (memory extraction, compression,
        // smart approval) because they read from the same settings.
        settings = settings.with_turn_overrides(
            turn.provider_override.as_deref(),
            turn.model_override.as_deref(),
        );

        // 这三项在"键不存在"时要回退到**环境配置**而不是控制台缺省值，所以走
        // `raw` 读取，保持与改造前一致。
        let max_steps = settings
            .raw("max_steps")
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(runtime.config.max_steps.max(1) as usize);
        let approval_enabled = settings
            .raw("approval_enabled")
            .map(|value| {
                crate::services::settings::parse_bool(value, runtime.config.approval_enabled)
            })
            .unwrap_or(runtime.config.approval_enabled);
        let approval_mode = ApprovalMode::parse(
            settings
                .raw("approval_mode")
                .unwrap_or(&runtime.config.approval_mode),
        );
        // 审批策略必须在这里定下来：`pre_llm_call` 的 shell/webhook 钩子可能改写
        // `user_settings`，改造前用的是钩子**之前**的值，这里保持同一时点。
        let approval = ApprovalPolicy {
            enabled: approval_enabled,
            mode: approval_mode,
            always_allow: settings.always_allow_commands.clone(),
            allowed_tools: settings.allowed_tools.clone(),
            disabled_tools: settings.disabled_tools.clone(),
        };
        let max_turn_tokens = settings.max_turn_tokens;
        let daily_token_budget = settings.daily_token_budget;
        let input_price = settings.input_cost_per_million;
        let output_price = settings.output_cost_per_million;

        if daily_token_budget > 0 {
            let day_start = format!("{}T00:00:00.000Z", Utc::now().format("%Y-%m-%d"));
            let used_today =
                crate::db::turns::tokens_since(&runtime.db, &turn.user_id, &day_start).await?;
            if used_today >= daily_token_budget {
                runtime.fail(turn, "daily token budget exceeded").await?;
                return Ok(None);
            }
        }

        let memory_vector = runtime.memory_query_vector(turn).await;
        let context_files = runtime.load_context_files(&turn.user_id).await;
        let provider = settings
            .raw("model_provider")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| runtime.config.model_provider.clone());
        if provider.trim().is_empty() {
            runtime
                .fail(turn, "no model configured; choose a model in the console")
                .await?;
            return Ok(None);
        }
        if !runtime.providers.is_available(&provider) {
            runtime
                .fail(
                    turn,
                    &format!("model provider '{provider}' is not configured"),
                )
                .await?;
            return Ok(None);
        }
        // "mock-1" is the legacy seeded default, not a user choice. When the
        // active provider is real, use its configured model instead of sending
        // the mock name to a remote API.
        let model = configured_model
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .filter(|value| !(value.as_str() == "mock-1" && provider.as_str() != "mock"))
            .or_else(|| runtime.providers.default_model(&provider))
            .filter(|value| !value.trim().is_empty());
        let Some(model) = model else {
            let message = format!("no model configured for provider '{provider}'");
            runtime.fail(turn, &message).await?;
            return Ok(None);
        };
        let model_profile = model_profiles::get(&runtime.db, &provider, &model).await?;
        // A model profile is the most specific context budget. A bot-level
        // budget still caps it so per-bot safeguards are not bypassed.
        let max_context_tokens = match (
            model_profile
                .as_ref()
                .and_then(|profile| profile.context_window),
            bot_context_tokens,
        ) {
            (Some(window), Some(bot_limit)) => window.min(bot_limit),
            (Some(window), None) => window,
            (None, _) => settings.max_context_tokens,
        }
        .max(1);
        let supports_images = model_profile
            .as_ref()
            .is_none_or(model_profiles::Profile::images_enabled);

        let user_turns =
            crate::db::messages::count_user_messages(&runtime.db, &turn.conversation_id).await?;
        let user_message =
            crate::db::messages::last_user_content(&runtime.db, &turn.conversation_id)
                .await?
                .unwrap_or_default();
        let is_first_turn = user_turns <= 1;
        if is_first_turn {
            hooks::emit(
                runtime.db.clone(),
                runtime.config.clone(),
                runtime.registry.executor().clone(),
                hooks::HookEvent {
                    user_id: turn.user_id.clone(),
                    bot_id: Some(turn.bot_id.clone()),
                    scope: turn_scope(turn),
                    event: "on_session_start",
                    data: json!({
                        "session_id": turn.conversation_id,
                        "turn_id": turn.id,
                        "model": model,
                        "platform": "api",
                    }),
                },
            );
        }
        let hook_context = hooks::pre_llm_call(
            &runtime.db,
            runtime.config.clone(),
            runtime.registry.executor(),
            &turn.user_id,
            Some(&turn.bot_id),
            &turn_scope(turn),
            json!({
                "session_id": turn.conversation_id,
                "turn_id": turn.id,
                "user_message": user_message,
                "is_first_turn": is_first_turn,
                "model": model,
                "provider": provider,
                "platform": "api",
            }),
        )
        .await
        .join("\n\n");

        Ok(Some(Self {
            settings,
            provider,
            model,
            max_context_tokens,
            max_steps,
            approval,
            max_turn_tokens,
            input_price,
            output_price,
            supports_images,
            model_profile,
            bot_context_tokens,
            memory_vector,
            context_files,
            user_message,
            hook_context,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::status::TurnStatus;
    use crate::state::build_state;
    use tempfile::TempDir;

    /// 造一个"能跑起来"的最小环境：mock provider + 一条会话 + 一个 queued turn。
    async fn setup(model_provider: &str) -> (TempDir, crate::state::AppState, TurnRow) {
        setup_with(model_provider, |_| {}).await
    }

    /// 直接 SQL 造会话与 turn（绕过 API）——单测只针对"准备阶段"这一小段，
    /// 因此不覆盖 `client_msg_id` 幂等、`created_at` 等 API 侧路径，那些由
    /// `tests/api.rs` / `tests/jobs.rs` 覆盖。
    async fn setup_with(
        model_provider: &str,
        tweak: impl FnOnce(&mut crate::config::Config),
    ) -> (TempDir, crate::state::AppState, TurnRow) {
        let dir = TempDir::new().unwrap();
        let mut config = crate::config::Config::build(dir.path().to_path_buf()).unwrap();
        config.model_provider = model_provider.into();
        config.executor_url = "http://127.0.0.1:9".into();
        tweak(&mut config);
        let state = build_state(config).await.unwrap();
        sqlx::query(
            "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES('conv-1', 'default', 'default', 'title', 'now', 'now')",
        )
        .execute(&state.db)
        .await
        .unwrap();
        let created = crate::db::now_iso();
        crate::db::turns::insert_queued(
            &state.db,
            crate::db::turns::NewTurn {
                id: "turn-1",
                conversation_id: "conv-1",
                user_id: "default",
                bot_id: "default",
                client_msg_id: Some("msg-1"),
                origin: "interactive",
                system_prompt: None,
                provider_override: None,
                model_override: None,
                created_at: &created,
            },
        )
        .await
        .unwrap();
        let turn = crate::db::turns::get(&state.db, "turn-1")
            .await
            .unwrap()
            .unwrap();
        (dir, state, turn)
    }

    /// provider 没配置时，`prepare` 必须把失败落库并返回 `None`——不能把错误
    /// 抛上去让 `run_turn` 记一条重复的错误日志。
    #[tokio::test]
    async fn prepare_fails_closed_when_provider_is_missing() {
        let (_dir, state, turn) = setup("").await;
        let plan = TurnPlan::prepare(&state.runtime, &turn).await.unwrap();
        assert!(plan.is_none());
        let stored = crate::db::turns::get(&state.db, "turn-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.status, TurnStatus::Failed);
        assert!(
            stored
                .error
                .as_deref()
                .is_some_and(|error| error.contains("no model configured")),
            "unexpected error: {:?}",
            stored.error
        );
    }

    /// 日预算已经用完时同理：`prepare` 直接落库结束。
    #[tokio::test]
    async fn prepare_stops_when_daily_budget_is_exhausted() {
        let (_dir, state, turn) = setup("mock").await;
        sqlx::query(
            "INSERT INTO user_settings(user_id, key, value) VALUES('default', 'daily_token_budget', '10')",
        )
        .execute(&state.db)
        .await
        .unwrap();
        // 已经用掉 20 个 token。
        crate::db::turns::add_usage(&state.db, "turn-1", 10, 10, 20, 0.0)
            .await
            .unwrap();
        let plan = TurnPlan::prepare(&state.runtime, &turn).await.unwrap();
        assert!(plan.is_none());
        let stored = crate::db::turns::get(&state.db, "turn-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.status, TurnStatus::Failed);
        assert_eq!(stored.error.as_deref(), Some("daily token budget exceeded"));
    }

    /// 模型优先级：逐轮覆盖 > bot 的 settings_json > 用户设置。
    #[tokio::test]
    async fn prepare_applies_model_precedence() {
        let (_dir, state, turn) = setup("mock").await;
        sqlx::query(
            "INSERT INTO user_settings(user_id, key, value) VALUES('default', 'model', 'user-model')",
        )
        .execute(&state.db)
        .await
        .unwrap();
        // bot 层覆盖用户层。
        sqlx::query(
            "UPDATE bots SET settings_json = '{\"model\":\"bot-model\"}' WHERE id = 'default'",
        )
        .execute(&state.db)
        .await
        .unwrap();
        let plan = TurnPlan::prepare(&state.runtime, &turn)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(plan.model, "bot-model");

        // 逐轮覆盖再压过 bot 层。
        sqlx::query("UPDATE turns SET model_override = 'turn-model' WHERE id = 'turn-1'")
            .execute(&state.db)
            .await
            .unwrap();
        let turn = crate::db::turns::get(&state.db, "turn-1")
            .await
            .unwrap()
            .unwrap();
        let plan = TurnPlan::prepare(&state.runtime, &turn)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(plan.model, "turn-model");
    }

    /// 审批设置随 plan 一起出来，且 `approval_enabled` 缺键时回退**环境配置**
    /// 而不是控制台缺省值。
    #[tokio::test]
    async fn prepare_reads_approval_settings_with_config_fallback() {
        // 环境配置里把审批关掉。
        let (_dir, state, turn) = setup_with("mock", |config| {
            config.approval_enabled = false;
            config.approval_mode = "strict".into();
        })
        .await;
        // `db::seed_settings` 会把 config 里的这几个值写进 `settings` 表；不删掉的话
        // `raw(...)` 永远命中，"缺键时回退 config"这条分支根本执行不到。
        sqlx::query(
            "DELETE FROM settings WHERE key IN ('approval_enabled', 'approval_mode', 'max_steps')",
        )
        .execute(&state.db)
        .await
        .unwrap();
        let plan = TurnPlan::prepare(&state.runtime, &turn)
            .await
            .unwrap()
            .unwrap();
        assert!(
            !plan.approval.enabled,
            "缺键时应回退 config.approval_enabled"
        );
        assert_eq!(plan.approval.mode, ApprovalMode::Strict);

        // 用户显式写了就按用户的来。
        sqlx::query(
            "INSERT INTO user_settings(user_id, key, value) VALUES('default', 'approval_enabled', '1')",
        )
        .execute(&state.db)
        .await
        .unwrap();
        let plan = TurnPlan::prepare(&state.runtime, &turn)
            .await
            .unwrap()
            .unwrap();
        assert!(plan.approval.enabled);
    }

    /// 日预算的边界是 `used >= budget`：刚好用完也应当拦住（不是 `>`）。
    #[tokio::test]
    async fn daily_budget_boundary_is_inclusive() {
        let (_dir, state, turn) = setup("mock").await;
        sqlx::query(
            "INSERT INTO user_settings(user_id, key, value) VALUES('default', 'daily_token_budget', '10')",
        )
        .execute(&state.db)
        .await
        .unwrap();
        crate::db::turns::add_usage(&state.db, "turn-1", 5, 5, 10, 0.0)
            .await
            .unwrap();
        let plan = TurnPlan::prepare(&state.runtime, &turn).await.unwrap();
        assert!(plan.is_none(), "用满预算就应当拦住");
    }

    /// provider 配了但没注册：错误消息与"没配模型"要能区分开，否则排查时看不出是
    /// 环境变量写错还是注册表里没这个 provider。
    #[tokio::test]
    async fn prepare_reports_an_unavailable_provider() {
        let (_dir, state, turn) = setup("nope-not-registered").await;
        let plan = TurnPlan::prepare(&state.runtime, &turn).await.unwrap();
        assert!(plan.is_none());
        let stored = crate::db::turns::get(&state.db, "turn-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            stored.error.as_deref(),
            Some("model provider 'nope-not-registered' is not configured")
        );
    }
}
