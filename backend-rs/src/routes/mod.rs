pub mod approvals;
pub mod auth;
pub mod compress;
pub mod conversations;
pub mod files;
pub mod health;
pub mod jobs;
pub mod mcp;
pub mod metrics;
pub mod push;
pub mod search;
pub mod settings;
pub mod skills;
pub mod subagents;
pub mod sync;
pub mod turns;
pub mod webhooks;
pub mod ws;

use axum::Router;
use axum::routing::{get, post, put};
use tower_http::trace::TraceLayer;

use crate::state::AppState;

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/v1/health", get(health::health))
        .route("/v1/setup/status", get(auth::setup_status))
        .route("/v1/pair", post(auth::pair))
        .route("/v1/me", get(auth::me))
        .route("/v1/mcp/servers", get(mcp::list).post(mcp::create))
        .route(
            "/v1/mcp/servers/{server_id}",
            get(mcp::get).patch(mcp::update).delete(mcp::delete),
        )
        .route("/v1/mcp/servers/{server_id}/refresh", post(mcp::refresh))
        .route("/v1/mcp/tools", get(mcp::tools))
        .route("/v1/mcp/call", post(mcp::call))
        .route("/v1/webhooks", get(webhooks::list).post(webhooks::create))
        .route(
            "/v1/webhooks/{webhook_id}",
            get(webhooks::get)
                .patch(webhooks::update)
                .delete(webhooks::delete),
        )
        .route("/v1/hooks/{secret}", post(webhooks::trigger))
        .route(
            "/v1/subagents",
            get(subagents::list).post(subagents::create),
        )
        .route("/v1/subagents/{run_id}", get(subagents::get))
        .route("/v1/skills", get(skills::list).post(skills::upsert))
        .route("/v1/skills/{name}", get(skills::get).delete(skills::delete))
        .route("/v1/jobs", get(jobs::list).post(jobs::create))
        .route(
            "/v1/jobs/{job_id}",
            get(jobs::get).patch(jobs::update).delete(jobs::delete),
        )
        .route("/v1/jobs/{job_id}/runs", get(jobs::runs))
        .route("/v1/jobs/{job_id}/run", post(jobs::run))
        .route("/v1/files", get(files::list).post(files::upload))
        .route("/v1/files/{file_id}", get(files::download))
        .route("/v1/metrics", get(metrics::metrics))
        .route("/v1/heartbeat", get(metrics::heartbeat))
        .route("/v1/search", get(search::search))
        .route(
            "/v1/conversations/{conversation_id}/compress",
            post(compress::compress),
        )
        .route("/v1/settings", get(settings::get).put(settings::update))
        .route("/v1/sync", get(sync::sync))
        .route("/v1/approvals", get(approvals::list))
        .route(
            "/v1/approvals/{approval_id}/decision",
            post(approvals::decide),
        )
        .route("/v1/devices/{device_id}/push", put(push::register))
        .route("/v1/devices", get(auth::list_devices))
        .route(
            "/v1/devices/{device_id}",
            axum::routing::delete(auth::revoke_device),
        )
        .route(
            "/v1/conversations",
            get(conversations::list).post(conversations::create),
        )
        .route(
            "/v1/conversations/{conversation_id}",
            get(conversations::get_one),
        )
        .route(
            "/v1/conversations/{conversation_id}/messages",
            get(conversations::messages),
        )
        .route(
            "/v1/conversations/{conversation_id}/turns",
            post(turns::create),
        )
        .route("/v1/turns/{turn_id}", get(turns::get_one))
        .route("/v1/turns/{turn_id}/cancel", post(turns::cancel))
        .route("/v1/stream", get(ws::stream))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
