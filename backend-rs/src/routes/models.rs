use axum::{Json, extract::State};
use serde_json::{Value, json};

use crate::{auth::Device, services::settings, state::AppState};

#[derive(serde::Deserialize)]
pub struct ModelQuery {
    #[serde(default)]
    refresh: bool,
}

pub async fn models(
    State(state): State<AppState>,
    device: Device,
    axum::extract::Query(query): axum::extract::Query<ModelQuery>,
) -> Json<Value> {
    let force = query.refresh
        && crate::auth::user_is_admin(&state, &device.user_id)
            .await
            .unwrap_or(false);
    state.providers.refresh_models(force).await;
    let created = chrono::Utc::now().timestamp();
    let settings = settings::raw_user_settings(&state.db, &device.user_id)
        .await
        .unwrap_or_default();
    let configured_provider = settings
        .get("model_provider")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| state.config.model_provider.clone());
    let mut data = vec![json!({
        "id": "wency",
        "object": "model",
        "created": created,
        "owned_by": "wency",
    })];
    for name in state.providers.names() {
        if name == "mock" && configured_provider != "mock" {
            continue;
        }
        data.push(json!({
            "id": name,
            "object": "model",
            "created": created,
            "owned_by": "wency",
        }));
        let catalog = state.providers.catalog(&name);
        let fallback = state
            .providers
            .default_model(&name)
            .filter(|id| !catalog.current && !catalog.models.iter().any(|m| m.id == *id));
        let entries = catalog
            .models
            .iter()
            .map(|entry| (&entry.id, entry.name.as_deref(), entry.capabilities.clone()))
            .chain(
                fallback
                    .iter()
                    .map(|id| (id, None, state.providers.capabilities(&name, id))),
            );
        for (model, display_name, caps) in entries {
            data.push(json!({
                "id": format!("{name}/{model}"),
                "name": display_name,
                "object": "model",
                "created": created,
                "owned_by": name,
                "discovered": catalog.current,
                "context_window":caps.context_window,
                "max_output_tokens":caps.max_output_tokens,
                "supports_images":caps.supports_images,
                "supports_reasoning":caps.supports_reasoning,
                "supports_reasoning_effort":caps.supports_reasoning_effort,
                "supports_tools":caps.supports_tools,
                "efforts": caps.reasoning.levels,
                "effort": caps.reasoning.default,
            }));
        }
    }
    Json(json!({"object": "list", "data": data}))
}
