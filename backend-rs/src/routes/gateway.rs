use super::*;
use axum::{Json, extract::State};
use serde_json::{Value, json};

pub async fn capabilities(
    State(state): State<AppState>,
    device: crate::auth::Device,
) -> Json<Value> {
    Json(
        json!({"mode":if state.config.gateway_only {"gateway"}else{"full"},"local_agent":state.config.runs_on_desktop(&device.user_id),"protocol":1,"inference":1,"shared_teams":1,"user_id":device.user_id,"device_id":device.id}),
    )
}

#[derive(serde::Serialize)]
struct GatewaySummary {
    requests: i64,
    running: i64,
    unresolved: i64,
    tokens: i64,
    amount_micros: i64,
    groups: i64,
    messages: i64,
}

async fn summary(
    State(s): State<AppState>,
    _: crate::auth::Admin,
) -> crate::error::ApiResult<Json<GatewaySummary>> {
    let (requests,running,unresolved,tokens,amount):(i64,i64,i64,i64,i64)=sqlx::query_as(
        "SELECT count(*),count(*) FILTER(WHERE status='running'),count(*) FILTER(WHERE settlement='unresolved'),
        coalesce(sum(input_tokens+output_tokens),0),coalesce(sum(amount_micros) FILTER(WHERE settlement IN ('settled','adjusted')),0) FROM inference_requests"
    ).fetch_one(&s.db).await?;
    let (groups, messages): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM shared_teams),(SELECT count(*) FROM shared_messages)",
    )
    .fetch_one(&s.db)
    .await?;
    Ok(Json(GatewaySummary {
        requests,
        running,
        unresolved,
        tokens,
        amount_micros: amount,
        groups,
        messages,
    }))
}

async fn spec() -> Json<Value> {
    let mut doc: Value = serde_json::from_str(include_str!("../../openapi.json")).expect("OpenAPI");
    if let Some(paths) = doc["paths"].as_object_mut() {
        paths.retain(|name, _| {
            if name == "/v1/admin/usage" {
                return true;
            }
            matches!(
                name.trim_start_matches("/v1/")
                    .split('/')
                    .next()
                    .unwrap_or_default(),
                "health"
                    | "ready"
                    | "capabilities"
                    | "setup"
                    | "auth"
                    | "pair"
                    | "me"
                    | "models"
                    | "model-choices"
                    | "settings"
                    | "avatars"
                    | "model-profiles"
                    | "config"
                    | "providers"
                    | "secrets"
                    | "audit"
                    | "users"
                    | "devices"
                    | "stream"
                    | "inference"
                    | "shared-teams"
                    | "gateway"
            ) && !name.ends_with("/push")
                && name != "/v1/model-choices/effects"
        });
        if let Some(choices) = paths
            .get_mut("/v1/model-choices")
            .and_then(|v| v.as_object_mut())
        {
            choices.retain(|k, _| k == "get");
        }
    }
    Json(doc)
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .merge(inference::router())
        .merge(shared_teams::router())
        .route("/v1/capabilities", get(capabilities))
        .route("/v1/health", get(health::health))
        .route("/v1/ready", get(health::ready))
        .route("/v1/openapi.json", get(spec))
        .route("/openapi.json", get(spec))
        .route("/v1/setup/status", get(auth::setup_status))
        .route("/v1/auth/login", post(auth::login))
        .route("/v1/auth/password", post(auth::change_password))
        .route("/v1/auth/password/setup", post(auth::setup_password))
        .route("/v1/pair", post(auth::pair))
        .route("/v1/pair/codes", post(auth::create_code))
        .route("/v1/me", get(auth::me))
        .route("/v1/models", get(openai::models))
        .route("/v1/model-choices", get(model_choices::list))
        .route("/v1/settings", get(settings::get).put(settings::update))
        .route("/v1/gateway/summary", get(summary))
        .route("/v1/admin/usage", get(metrics::admin_usage))
        .route("/v1/avatars/{id}", get(settings::photo))
        .route(
            "/v1/model-profiles",
            get(model_profiles::list)
                .put(model_profiles::upsert)
                .delete(model_profiles::delete),
        )
        .route("/v1/config", get(config::get).put(config::update))
        .route("/v1/config/restart", post(config::restart))
        .route(
            "/v1/providers",
            get(providers::list).post(providers::create),
        )
        .route(
            "/v1/providers/{name}",
            put(providers::update).delete(providers::delete),
        )
        .route("/v1/secrets", get(secrets::list))
        .route("/v1/secrets/rotate", post(secrets::rotate))
        .route(
            "/v1/secrets/{name}",
            put(secrets::put).delete(secrets::delete),
        )
        .route("/v1/audit", get(audit::list))
        .route("/v1/users", get(users::list).post(users::create))
        .route("/v1/users/{user_id}/resources", get(users::resources))
        .route(
            "/v1/users/{user_id}",
            patch(users::update).delete(users::delete),
        )
        .route("/v1/devices", get(auth::list_devices))
        .route(
            "/v1/devices/{device_id}",
            axum::routing::delete(auth::revoke_device),
        )
        .route(
            "/v1/devices/{device_id}/rotate",
            post(auth::rotate_device_token),
        )
        .route("/v1/stream", get(ws::stream))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
