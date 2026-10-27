pub mod approvals;
pub mod audit;
pub mod auth;
pub mod backups;
pub mod bots;
pub mod browser_credentials;
pub mod compress;
pub mod config;
pub mod conversations;
pub mod files;
pub mod goals;
pub mod health;
pub mod heartbeats;
pub mod hooks;
pub mod jobs;
pub mod mcp;
pub mod memories;
pub mod metrics;
pub mod model_profiles;
pub mod notifications;
pub mod openai;
pub mod openapi;
pub mod plugins;
pub mod providers;
pub mod push;
pub mod search;
pub mod secrets;
pub mod settings;
pub mod skills;
pub mod snapshots;
pub mod subagents;
pub mod sync;
pub mod turns;
pub mod users;
pub mod webhooks;
pub mod ws;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, patch, post, put};
use tower_http::trace::TraceLayer;

use crate::state::AppState;

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/v1/health", get(health::health))
        .route("/v1/ready", get(health::ready))
        .route("/v1/openapi.json", get(openapi::spec))
        .route("/openapi.json", get(openapi::spec))
        .route("/v1/setup/status", get(auth::setup_status))
        .route("/v1/auth/login", post(auth::login))
        .route("/v1/auth/password", post(auth::change_password))
        .route("/v1/auth/password/setup", post(auth::setup_password))
        .route("/v1/pair", post(auth::pair))
        .route("/v1/pair/codes", post(auth::create_code))
        .route("/v1/me", get(auth::me))
        // OpenAI-compatible surface for external clients. Inline images make
        // requests larger than Axum's 2MB default.
        .route("/v1/models", get(openai::models))
        // Batch embeddings send many long inputs, which can exceed Axum's 2MB
        // default long before the model's own token budget is anywhere near.
        .route(
            "/v1/embeddings",
            post(openai::embeddings).layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route(
            "/v1/chat/completions",
            post(openai::chat_completions).layer(DefaultBodyLimit::max(24 * 1024 * 1024)),
        )
        .route("/v1/bots", get(bots::list).post(bots::create))
        .route("/v1/goals", get(goals::list).post(goals::create))
        .route("/v1/memories", get(memories::list).post(memories::add))
        .route("/v1/memories/search", get(memories::search))
        .route(
            "/v1/memories/{memory_id}",
            patch(memories::update).delete(memories::delete),
        )
        .route(
            "/v1/goals/{goal_id}",
            patch(goals::update).delete(goals::delete),
        )
        .route(
            "/v1/bots/{bot_id}",
            get(bots::get).patch(bots::update).delete(bots::archive),
        )
        .route("/v1/bots/{bot_id}/restore", post(bots::restore))
        .route(
            "/v1/bots/{bot_id}/settings",
            get(bots::get_settings).put(bots::update_settings),
        )
        .route("/v1/mcp/servers", get(mcp::list).post(mcp::create))
        .route(
            "/v1/mcp/servers/{server_id}",
            get(mcp::get).patch(mcp::update).delete(mcp::delete),
        )
        .route("/v1/mcp/servers/{server_id}/refresh", post(mcp::refresh))
        .route("/v1/mcp/tools", get(mcp::tools))
        .route("/v1/mcp/call", post(mcp::call))
        .route("/v1/lifecycle-hooks", get(hooks::list).post(hooks::create))
        .route(
            "/v1/lifecycle-hooks/{hook_id}",
            patch(hooks::update).delete(hooks::delete),
        )
        .route(
            "/v1/lifecycle-hooks/{hook_id}/deliveries",
            get(hooks::deliveries),
        )
        .route("/v1/lifecycle-hooks/{hook_id}/test", post(hooks::test))
        .route("/v1/plugins", get(plugins::list))
        .route("/v1/webhooks", get(webhooks::list).post(webhooks::create))
        .route(
            "/v1/webhooks/{webhook_id}",
            get(webhooks::get)
                .patch(webhooks::update)
                .delete(webhooks::delete),
        )
        .route(
            "/v1/webhooks/{webhook_id}/rotate-secret",
            post(webhooks::rotate_secret),
        )
        .route(
            "/v1/webhooks/{webhook_id}/deliveries",
            get(webhooks::deliveries),
        )
        .route("/v1/hooks/{secret}", post(webhooks::trigger))
        .route(
            "/v1/subagents",
            get(subagents::list).post(subagents::create),
        )
        .route("/v1/subagents/{run_id}", get(subagents::get))
        .route("/v1/subagents/{run_id}/cancel", post(subagents::cancel))
        .route("/v1/skills", get(skills::list).post(skills::upsert))
        .route("/v1/skills/curator", get(skills::curator))
        .route("/v1/skills/{name}", get(skills::get).delete(skills::delete))
        .route("/v1/skills/{name}/archive", post(skills::archive))
        .route("/v1/jobs", get(jobs::list).post(jobs::create))
        .route(
            "/v1/jobs/{job_id}",
            get(jobs::get).patch(jobs::update).delete(jobs::delete),
        )
        .route("/v1/jobs/{job_id}/runs", get(jobs::runs))
        .route("/v1/jobs/{job_id}/run", post(jobs::run))
        .route("/v1/jobs/{job_id}/cancel", post(jobs::cancel))
        // Multipart uploads silently cap at Axum's 2MB default unless the route
        // raises the limit, which would make the documented 50MB unreachable.
        .route(
            "/v1/files",
            get(files::list)
                .post(files::upload)
                .layer(DefaultBodyLimit::max(files::MAX_FILE_BYTES)),
        )
        .route(
            "/v1/files/{file_id}",
            get(files::download).delete(files::delete),
        )
        .route("/v1/files/{file_id}/text", get(files::text))
        .route("/v1/metrics", get(metrics::metrics))
        .route("/v1/metrics/prometheus", get(metrics::prometheus))
        .route("/v1/heartbeat", get(metrics::heartbeat))
        .route("/v1/search", get(search::search))
        .route("/v1/search/index", post(search::index))
        .route(
            "/v1/conversations/{conversation_id}/compress",
            post(compress::compress),
        )
        .route("/v1/settings", get(settings::get).put(settings::update))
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
        .route(
            "/v1/browser/credentials",
            get(browser_credentials::list)
                .put(browser_credentials::put)
                .delete(browser_credentials::delete),
        )
        .route("/v1/secrets", get(secrets::list))
        .route("/v1/secrets/rotate", post(secrets::rotate))
        .route(
            "/v1/secrets/{name}",
            put(secrets::put).delete(secrets::delete),
        )
        .route(
            "/v1/snapshots",
            get(snapshots::list).post(snapshots::create),
        )
        .route(
            "/v1/snapshots/{snapshot_id}/restore",
            post(snapshots::restore),
        )
        .route("/v1/snapshots/{snapshot_id}/diff", get(snapshots::diff))
        .route("/v1/sync", get(sync::sync))
        .route("/v1/audit", get(audit::list))
        // User administration: the console is the only client, so these stay
        // behind the admin role rather than being reachable by every device.
        .route("/v1/users", get(users::list).post(users::create))
        .route(
            "/v1/users/{user_id}",
            patch(users::update).delete(users::delete),
        )
        .route("/v1/backups", get(backups::list).post(backups::create))
        .route("/v1/backups/{name}/verify", get(backups::verify))
        .route("/v1/notifications", get(notifications::list))
        .route(
            "/v1/notifications/unread-count",
            get(notifications::unread_count),
        )
        .route("/v1/notifications/read-all", post(notifications::read_all))
        .route(
            "/v1/notifications/{notification_id}",
            axum::routing::delete(notifications::delete),
        )
        .route(
            "/v1/notifications/{notification_id}/read",
            post(notifications::read),
        )
        .route(
            "/v1/notifications/{notification_id}/unread",
            post(notifications::unread),
        )
        .route("/v1/approvals", get(approvals::list))
        .route("/v1/approvals/{approval_id}", get(approvals::get))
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
            "/v1/devices/{device_id}/rotate",
            post(auth::rotate_device_token),
        )
        .route(
            "/v1/conversations",
            get(conversations::list).post(conversations::create),
        )
        .route(
            "/v1/conversations/{conversation_id}",
            get(conversations::get_one)
                .patch(conversations::update)
                .delete(conversations::delete),
        )
        .route(
            "/v1/conversations/{conversation_id}/branch",
            post(conversations::branch),
        )
        .route(
            "/v1/conversations/{conversation_id}/messages/{seq}",
            axum::routing::delete(conversations::delete_message),
        )
        .route(
            "/v1/conversations/{conversation_id}/messages/{seq}/regenerate",
            post(conversations::regenerate),
        )
        .route(
            "/v1/conversations/{conversation_id}/messages",
            get(conversations::messages),
        )
        .route(
            "/v1/conversations/{conversation_id}/export",
            get(conversations::export),
        )
        .route(
            "/v1/conversations/{conversation_id}/turns",
            post(turns::create),
        )
        .route(
            "/v1/conversations/{conversation_id}/heartbeat",
            get(heartbeats::get)
                .put(heartbeats::set)
                .delete(heartbeats::delete),
        )
        .route(
            "/v1/conversations/{conversation_id}/heartbeat/pause",
            post(heartbeats::pause),
        )
        .route(
            "/v1/conversations/{conversation_id}/heartbeat/resume",
            post(heartbeats::resume),
        )
        .route("/v1/turns/{turn_id}", get(turns::get_one))
        .route("/v1/turns/{turn_id}/cancel", post(turns::cancel))
        .route("/v1/stream", get(ws::stream))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
