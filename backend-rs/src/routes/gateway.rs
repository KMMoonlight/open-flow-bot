use super::*;
use axum::{Json, extract::State};
use serde_json::{Value, json};

pub async fn capabilities(device: crate::auth::Device) -> Json<Value> {
    Json(
        json!({"mode":"gateway","local_agent":true,"protocol":1,"inference":1,"shared_teams":1,"user_id":device.user_id,"device_id":device.id}),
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

fn collect_references(value: &Value, names: &mut std::collections::BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            if let Some(name) = fields
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|s| s.strip_prefix("#/components/schemas/"))
            {
                names.insert(name.to_owned());
            }
            for child in fields.values() {
                collect_references(child, names);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_references(child, names);
            }
        }
        _ => {}
    }
}

async fn spec() -> Json<Value> {
    let mut doc: Value = serde_json::from_str(include_str!("../../openapi.json")).expect("OpenAPI");
    if let Some(paths) = doc["paths"].as_object_mut() {
        paths.retain(|name, _| {
            if matches!(name.as_str(), "/v1/admin/usage" | "/v1/model-choices") {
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
        });
        if let Some(choices) = paths
            .get_mut("/v1/model-choices")
            .and_then(Value::as_object_mut)
        {
            choices.retain(|key, _| key == "get");
        }
    }
    let mut pending = std::collections::BTreeSet::new();
    collect_references(&doc["paths"], &mut pending);
    if let Some(schemas) = doc["components"]["schemas"].as_object_mut() {
        let mut available = std::mem::take(schemas);
        while let Some(name) = pending.pop_first() {
            if let Some(schema) = available.remove(&name) {
                collect_references(&schema, &mut pending);
                schemas.insert(name, schema);
            }
        }
    }
    if let Some(object) = doc.as_object_mut() {
        object.remove("tags");
    }
    doc["info"]["description"] = json!("OpenFlow 网关提供账号、推理、共享群和管理接口。");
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
        .route("/v1/models", get(models::models))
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
