pub(crate) struct AuxModel {
    pub provider: String,
    pub model: String,
}

pub(crate) async fn resolve_aux_model(
    db: &sqlx::SqlitePool,
    config: &crate::config::Config,
    user_id: &str,
    bot_id: &str,
) -> AuxModel {
    let layers = match crate::services::settings::load_layers(db, user_id, bot_id).await {
        Ok(layers) => Some(layers),
        Err(error) => {
            tracing::warn!(%error, "读取设置失败，辅助模型回退到环境配置");
            None
        }
    };
    let bot_field = |key: &str| {
        layers
            .as_ref()
            .and_then(|layers| layers.bot_json.get(key))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let user_field = |key: &str| {
        layers
            .as_ref()
            .and_then(|layers| layers.user.raw(key))
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };

    let provider = bot_field("model_provider")
        .or_else(|| user_field("model_provider"))
        .unwrap_or_else(|| config.model_provider.clone());
    let model = bot_field("model")
        .filter(|value| value != "mock-1")
        .or_else(|| user_field("model").filter(|value| value != "mock-1"))
        .unwrap_or_default();
    AuxModel { provider, model }
}

pub(crate) fn auxiliary_route_list(
    provider: Option<&str>,
    model: Option<&str>,
    fallback_provider: Option<&str>,
    fallback_model: Option<&str>,
    primary_provider: &str,
    primary_model: &str,
) -> Vec<(String, String)> {
    let mut routes: Vec<(String, String)> = vec![];
    if let Some(model) = model {
        routes.push((
            provider.unwrap_or(primary_provider).to_string(),
            model.to_string(),
        ));
    }
    if let Some(model) = fallback_model {
        routes.push((
            fallback_provider.unwrap_or(primary_provider).to_string(),
            model.to_string(),
        ));
    }
    routes.push((primary_provider.to_string(), primary_model.to_string()));
    let mut deduped = Vec::with_capacity(routes.len());
    for route in routes {
        if !deduped
            .iter()
            .any(|existing: &(String, String)| existing == &route)
        {
            deduped.push(route);
        }
    }
    deduped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::build_state;
    use tempfile::TempDir;

    #[test]
    fn auxiliary_routes_try_task_then_fallback_then_primary() {
        let routes = auxiliary_route_list(
            Some("openai"),
            Some("gpt-4o-mini"),
            Some("anthropic"),
            Some("claude-haiku-5-5"),
            "anthropic",
            "claude-sonnet-5-5",
        );
        assert_eq!(
            routes,
            vec![
                ("openai".to_string(), "gpt-4o-mini".to_string()),
                ("anthropic".to_string(), "claude-haiku-5-5".to_string()),
                ("anthropic".to_string(), "claude-sonnet-5-5".to_string()),
            ]
        );
    }

    #[test]
    fn auxiliary_routes_inherit_the_primary_provider_and_dedupe() {
        let routes = auxiliary_route_list(
            None,
            Some("gpt-4o-mini"),
            None,
            Some("claude-sonnet-5-5"),
            "anthropic",
            "claude-sonnet-5-5",
        );
        assert_eq!(
            routes,
            vec![
                ("anthropic".to_string(), "gpt-4o-mini".to_string()),
                ("anthropic".to_string(), "claude-sonnet-5-5".to_string()),
            ]
        );

        let routes = auxiliary_route_list(None, None, None, None, "openai", "gpt-5");
        assert_eq!(routes, vec![("openai".to_string(), "gpt-5".to_string())]);

        let routes =
            auxiliary_route_list(Some("openai"), Some("gpt-5"), None, None, "openai", "gpt-5");
        assert_eq!(routes, vec![("openai".to_string(), "gpt-5".to_string())]);
    }

    async fn state_with(config: &mut crate::config::Config) -> (TempDir, crate::state::AppState) {
        let dir = TempDir::new().unwrap();
        let mut built = crate::config::Config::build(dir.path().to_path_buf()).unwrap();
        built.model_provider = config.model_provider.clone();
        let state = build_state(built).await.unwrap();
        (dir, state)
    }

    #[tokio::test]
    async fn aux_model_prefers_bot_then_user_then_config() {
        let mut config = crate::config::Config::build(std::env::temp_dir()).unwrap();
        config.model_provider = "mock".into();
        let (_dir, state) = state_with(&mut config).await;

        let model = resolve_aux_model(&state.db, &config, "default", "default").await;
        assert_eq!(model.provider, "mock");
        assert_eq!(model.model, "");

        sqlx::query(
            "INSERT INTO user_settings(user_id, key, value) VALUES('default', 'model_provider', 'user-provider'), ('default', 'model', 'user-model')",
        )
        .execute(&state.db)
        .await
        .unwrap();
        let model = resolve_aux_model(&state.db, &config, "default", "default").await;
        assert_eq!(model.provider, "user-provider");
        assert_eq!(model.model, "user-model");

        sqlx::query(
            "UPDATE bots SET settings_json = '{\"model_provider\":\"bot-provider\",\"model\":\"bot-model\"}' WHERE id = 'default'",
        )
        .execute(&state.db)
        .await
        .unwrap();
        let model = resolve_aux_model(&state.db, &config, "default", "default").await;
        assert_eq!(model.provider, "bot-provider");
        assert_eq!(model.model, "bot-model");
    }

    #[tokio::test]
    async fn aux_model_drops_the_legacy_mock_model_name() {
        let mut config = crate::config::Config::build(std::env::temp_dir()).unwrap();
        config.model_provider = "mock".into();
        let (_dir, state) = state_with(&mut config).await;
        sqlx::query(
            "INSERT INTO user_settings(user_id, key, value) VALUES('default', 'model', 'mock-1')",
        )
        .execute(&state.db)
        .await
        .unwrap();
        let model = resolve_aux_model(&state.db, &config, "default", "default").await;
        assert_eq!(model.model, "");
    }
}
