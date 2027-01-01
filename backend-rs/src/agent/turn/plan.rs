use anyhow::Result;
use chrono::Utc;
use serde_json::{Value, json};

use crate::agent::runtime::{AgentRuntime, turn_scope};
use crate::db::models::TurnRow;
use crate::services::hooks;
use crate::services::model_profiles;
use crate::services::settings::{ApprovalMode, UserSettings};

pub(crate) struct ApprovalPolicy {
    pub enabled: bool,
    pub mode: ApprovalMode,
    pub always_allow: Vec<String>,
    pub allowed_tools: Vec<String>,
    pub disabled_tools: Vec<String>,
}

impl ApprovalPolicy {
    pub(super) fn load(runtime: &AgentRuntime, settings: &UserSettings) -> Self {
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
        Self {
            enabled: approval_enabled,
            mode: approval_mode,
            always_allow: settings.always_allow_commands.clone(),
            allowed_tools: settings.allowed_tools.clone(),
            disabled_tools: settings.disabled_tools.clone(),
        }
    }
}

pub(crate) struct TurnPlan {
    pub settings: UserSettings,
    pub provider: String,
    pub model: String,
    pub max_context_tokens: i64,
    pub max_steps: usize,
    pub approval: ApprovalPolicy,
    pub input_price: f64,
    pub output_price: f64,
    pub supports_images: bool,
    pub model_profile: crate::agent::model_capabilities::Capabilities,
    pub context_limits: crate::services::settings::ContextLimits,
    pub memory_vector: Option<Vec<f32>>,
    pub context_files: String,
    pub user_message: String,
    pub hook_context: String,
}

impl TurnPlan {
    pub(crate) fn route(
        runtime: &AgentRuntime,
        turn: &TurnRow,
        layers: &crate::services::settings::SettingsLayers,
    ) -> (String, Option<String>) {
        Self::bot_route(
            runtime,
            layers,
            turn.provider_override.as_deref(),
            turn.model_override.as_deref(),
        )
    }

    pub(crate) fn bot_route(
        runtime: &AgentRuntime,
        layers: &crate::services::settings::SettingsLayers,
        provider_override: Option<&str>,
        model_override: Option<&str>,
    ) -> (String, Option<String>) {
        Self::resolve_route(
            &runtime.config,
            &runtime.providers,
            layers,
            provider_override,
            model_override,
        )
    }

    pub(crate) fn resolve_route(
        config: &crate::config::Config,
        providers: &crate::agent::providers::ProviderRouter,
        layers: &crate::services::settings::SettingsLayers,
        provider_override: Option<&str>,
        model_override: Option<&str>,
    ) -> (String, Option<String>) {
        let settings = &layers.merged;
        let bot_settings = &layers.bot_json;
        let bot = &layers.bot;
        let configured_model = model_override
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
        let provider = provider_override
            .filter(|v| !v.trim().is_empty())
            .or_else(|| settings.raw("model_provider"))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| config.model_provider.clone());
        let model = configured_model
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .filter(|value| !(value.as_str() == "mock-1" && provider.as_str() != "mock"))
            .or_else(|| providers.default_model(&provider))
            .filter(|value| !value.trim().is_empty());
        (provider, model)
    }

    pub(crate) async fn prepare(runtime: &AgentRuntime, turn: &TurnRow) -> Result<Option<Self>> {
        let layers =
            crate::services::settings::load_layers(&runtime.db, &turn.user_id, &turn.bot_id)
                .await?;
        let mut settings = layers.merged.clone();
        let context_limits = layers.context_limits();
        let (provider, model) = Self::route(runtime, turn, &layers);
        settings = settings.with_turn_overrides(
            turn.provider_override.as_deref(),
            turn.model_override.as_deref(),
        );

        let max_steps = settings
            .raw("max_steps")
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(runtime.config.max_steps.max(1) as usize);
        let user_message =
            crate::db::messages::last_user_content(&runtime.db, &turn.conversation_id)
                .await?
                .unwrap_or_default();
        if !runtime.config.auto_memory
            || crate::services::memories::temporary_request(
                crate::services::memories::user_request(&user_message),
            )
        {
            settings.disabled_tools.push("memory".into());
        }
        let approval = ApprovalPolicy::load(runtime, &settings);
        let daily_token_budget = settings.daily_token_budget;
        let input_price = settings.input_cost_per_million;
        let output_price = settings.output_cost_per_million;

        if daily_token_budget > 0 {
            let day_start = format!("{}T00:00:00.000Z", Utc::now().format("%Y-%m-%d"));
            let used_today =
                crate::db::turns::tokens_since(&runtime.db, &turn.user_id, &day_start).await?;
            if used_today >= daily_token_budget {
                crate::services::alerts::Alert::Tokens
                    .set(
                        &runtime.db,
                        Some(&runtime.config),
                        &turn.user_id,
                        &turn.bot_id,
                        true,
                    )
                    .await;
                runtime.fail(turn, "daily token budget exceeded").await?;
                return Ok(None);
            }
        }

        crate::services::alerts::Alert::Tokens
            .set(
                &runtime.db,
                Some(&runtime.config),
                &turn.user_id,
                &turn.bot_id,
                false,
            )
            .await;
        let memory_vector = runtime.memory_query_vector(turn).await;
        let context_files = runtime.load_context_files(&turn.user_id).await;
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
        let Some(model) = model else {
            let message = format!("no model configured for provider '{provider}'");
            runtime.fail(turn, &message).await?;
            return Ok(None);
        };
        let model_profile = model_profiles::resolve(runtime, &provider, &model).await?;
        let max_context_tokens = context_limits.window(&model, model_profile.context_window);
        let supports_images = model_profile.supports_images != Some(false);

        let user_turns =
            crate::db::messages::count_user_messages(&runtime.db, &turn.conversation_id).await?;
        let is_first_turn = user_turns <= 1;
        if is_first_turn && turn.started_at.is_none() {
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
            input_price,
            output_price,
            supports_images,
            model_profile,
            context_limits,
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

    async fn setup(model_provider: &str) -> (TempDir, crate::state::AppState, TurnRow) {
        setup_with(model_provider, |_| {}).await
    }

    async fn setup_with(
        model_provider: &str,
        tweak: impl FnOnce(&mut crate::config::Config),
    ) -> (TempDir, crate::state::AppState, TurnRow) {
        let dir = TempDir::new().unwrap();
        let mut config = crate::config::Config::build(dir.path().to_path_buf()).unwrap();
        config.model_provider = model_provider.into();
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

    #[tokio::test]
    async fn prepare_stops_when_daily_budget_is_exhausted() {
        let (_dir, state, turn) = setup("mock").await;
        sqlx::query(
            "INSERT INTO user_settings(user_id, key, value) VALUES('default', 'daily_token_budget', '10')",
        )
        .execute(&state.db)
        .await
        .unwrap();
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

    #[tokio::test]
    async fn prepare_applies_model_precedence() {
        let (_dir, state, turn) = setup("mock").await;
        sqlx::query(
            "INSERT INTO user_settings(user_id, key, value) VALUES('default', 'model', 'user-model')",
        )
        .execute(&state.db)
        .await
        .unwrap();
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

    #[tokio::test]
    async fn model_metadata_sets_context_and_attachment_policy_on_first_turn() {
        let (_dir, state, mut turn) = setup("mock").await;
        let router = &state.runtime.providers;
        let model = "deepseek-flash";
        let capabilities = crate::agent::model_capabilities::Capabilities::for_model(
            "chat",
            model,
            &json!({
                "context_window": 1048576, "max_output_tokens": 8192,
                "input_modalities": ["text"], "supports_tools": false
            }),
        );
        router.register_catalog(
            "mock",
            router.get("mock"),
            Some(model.into()),
            vec![crate::agent::model_catalog::Model {
                id: model.into(),
                name: None,
                capabilities,
            }],
        );
        turn.model_override = Some(model.into());
        let plan = TurnPlan::prepare(&state.runtime, &turn)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(plan.max_context_tokens, 1048576);
        assert_eq!(plan.model_profile.options().max_output_tokens, Some(8192));
        assert!(!plan.supports_images);
        assert_eq!(plan.model_profile.supports_tools, Some(false));
    }

    #[tokio::test]
    async fn context_follows_the_selected_model_profile_and_bot_limit() {
        let (_dir, state, mut turn) = setup("mock").await;
        let resolve = |turn: TurnRow| {
            let runtime = state.runtime.clone();
            async move {
                TurnPlan::prepare(&runtime, &turn)
                    .await
                    .unwrap()
                    .unwrap()
                    .max_context_tokens
            }
        };
        assert_eq!(resolve(turn.clone()).await, 12_000);
        turn.model_override = Some("deepseek-flash".into());
        assert_eq!(resolve(turn.clone()).await, 1_000_000);
        sqlx::query("INSERT INTO model_profiles(provider, model, context_window, created_at, updated_at) VALUES('mock','deepseek-flash',64000,'now','now')")
            .execute(&state.db).await.unwrap();
        assert_eq!(resolve(turn.clone()).await, 64_000);
        sqlx::query(
            "UPDATE bots SET settings_json = '{\"max_context_tokens\":4000}' WHERE id = 'default'",
        )
        .execute(&state.db)
        .await
        .unwrap();
        assert_eq!(resolve(turn).await, 4_000);
    }

    #[tokio::test]
    async fn prepare_reads_approval_settings_with_config_fallback() {
        let (_dir, state, turn) = setup_with("mock", |config| {
            config.approval_enabled = false;
            config.approval_mode = "strict".into();
        })
        .await;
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
