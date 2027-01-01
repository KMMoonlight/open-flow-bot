pub mod approvals;
pub mod audit;
pub mod auth;
pub mod backups;
pub mod boards;
pub mod bots;
pub mod browser_credentials;
pub mod compress;
pub mod config;
pub mod conversations;
pub mod executions;
pub mod files;
mod gateway;
pub mod goals;
pub mod handoff;
pub mod health;
pub mod heartbeats;
pub mod hooks;
pub mod inference;
pub mod inspections;
pub mod instructions;
pub mod jobs;
pub mod library;
pub mod lookup;
pub mod mcp;
pub mod memories;
pub mod memory_control;
pub mod metrics;
pub mod model_choices;
pub mod model_profiles;
pub mod notifications;
pub mod openai;
pub mod openapi;
pub mod plugins;
pub mod projects;
pub mod providers;
pub mod push;
pub mod queue;
pub mod reports;
pub mod review;
pub mod routines;
pub mod search;
pub mod secrets;
pub mod settings;
pub mod shared_teams;
pub mod side;
pub mod skill_packages;
pub mod skills;
pub mod snapshots;
pub mod start;
pub mod subagents;
pub mod sync;
pub mod teams;
pub mod turns;
pub mod users;
pub mod web_push;
pub mod webhooks;
pub mod workbench;
pub mod ws;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, patch, post, put};
use tower_http::trace::TraceLayer;

use crate::state::AppState;

pub fn app(state: AppState) -> Router {
    if state.config.gateway_only {
        return gateway::app(state);
    }
    Router::new()
        .route("/v1/capabilities", get(gateway::capabilities))
        .merge(inference::router())
        .merge(shared_teams::router())
        .route("/v1/projects", get(projects::list).post(projects::create))
        .route(
            "/v1/projects/{id}",
            get(projects::room).post(projects::change),
        )
        .route(
            "/v1/projects/{id}/exchanges/preview",
            post(projects::share_preview),
        )
        .route("/v1/projects/{id}/exchanges", post(projects::share))
        .route(
            "/v1/projects/{id}/exchanges/{exchange}",
            get(projects::exchange).post(projects::respond),
        )
        .route(
            "/v1/projects/{id}/exchanges/{exchange}/versions/{edition}",
            get(projects::edition),
        )
        .route(
            "/v1/projects/{id}/session",
            get(projects::session).post(projects::edit_session),
        )
        .route("/v1/projects/{id}/changes", get(projects::changes))
        .route("/v1/projects/{id}/preview", post(projects::preview))
        .route(
            "/v1/projects/{id}/artifacts/{item}",
            get(projects::download),
        )
        .route_layer(axum::middleware::map_response(projects::private))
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
        .route(
            "/v1/turns/{turn_id}/workbench",
            get(workbench::panel).post(workbench::action),
        )
        .route("/v1/web-push", get(web_push::view).post(web_push::change))
        .route(
            "/v1/memory-control",
            get(memory_control::center).post(memory_control::edit),
        )
        .route(
            "/v1/memory-control/uses/{task_id}",
            get(memory_control::uses),
        )
        .route(
            "/v1/skill-library",
            get(library::list).post(library::create),
        )
        .route("/v1/skill-library/{skill_id}", post(library::change))
        .route("/v1/skill-library/{skill_id}/run", post(library::run))
        .route("/v1/turns/{turn_id}/browser", post(handoff::control))
        .route(
            "/v1/browser/environments",
            get(handoff::environments).post(handoff::change),
        )
        .route("/v1/browser/logins", get(handoff::list))
        .route(
            "/v1/browser/logins/{conversation_id}",
            delete(handoff::forget),
        )
        .route("/v1/file-checks", post(inspections::check))
        .route("/v1/file-checks/download", get(inspections::download))
        .route("/v1/documents/read", post(reports::read_document))
        .route("/v1/documents/drafts", post(reports::new_document))
        .route("/v1/reports", get(reports::center))
        .route("/v1/reports/connections", post(reports::connection))
        .route("/v1/reports/drafts/{id}", post(reports::draft))
        .route("/v1/model-choices/effects", get(model_choices::effects))
        .route(
            "/v1/model-choices",
            get(model_choices::list).post(model_choices::select),
        )
        .route("/v1/models", get(openai::models))
        .route(
            "/v1/embeddings",
            post(openai::embeddings).layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route(
            "/v1/chat/completions",
            post(openai::chat_completions).layer(DefaultBodyLimit::max(24 * 1024 * 1024)),
        )
        .route("/v1/bots", get(bots::list).post(bots::create))
        .route(
            "/v1/teams/{team_id}/boards",
            get(boards::list).post(boards::create),
        )
        .route(
            "/v1/conversations/{conversation_id}/delegations",
            post(boards::delegate),
        )
        .route(
            "/v1/conversations/{conversation_id}/delegations/{id}",
            get(boards::delegation),
        )
        .route("/v1/boards/{id}/actions", post(boards::change))
        .route("/v1/boards/{id}/files/{run}", get(boards::file))
        .route("/v1/board-notes/{id}", delete(boards::forget))
        .route("/v1/teams", get(teams::list).post(teams::create))
        .route("/v1/teams/{team_id}", get(teams::get).put(teams::update))
        .route("/v1/teams/{team_id}/messages", post(teams::send))
        .route("/v1/teams/{team_id}/files", get(teams::files))
        .route(
            "/v1/teams/{team_id}/files/{file_id}",
            get(teams::download)
                .patch(teams::pin)
                .delete(teams::withdraw),
        )
        .route("/v1/teams/{team_id}/people", post(teams::people))
        .route("/v1/teams/{team_id}/approvals", post(teams::approve))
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
        .route("/v1/skill-packages", get(skill_packages::list))
        .route("/v1/skill-packages/search", get(skill_packages::search))
        .route(
            "/v1/skill-packages/preview",
            post(skill_packages::preview).layer(DefaultBodyLimit::max(13 * 1024 * 1024)),
        )
        .route(
            "/v1/skill-packages/install",
            post(skill_packages::install).layer(DefaultBodyLimit::max(13 * 1024 * 1024)),
        )
        .route(
            "/v1/skill-packages/installed/{name}",
            get(skill_packages::detail).post(skill_packages::change),
        )
        .route("/v1/skills", get(skills::list).post(skills::upsert))
        .route("/v1/skills/curator", get(skills::curator))
        .route("/v1/skills/{name}", get(skills::get).delete(skills::delete))
        .route("/v1/skills/{name}/archive", post(skills::archive))
        .route(
            "/v1/conversations/{conversation_id}/routines",
            get(routines::list),
        )
        .route("/v1/routines/preview", post(routines::preview))
        .route("/v1/jobs/{job_id}/gaps", post(routines::acknowledge))
        .route("/v1/jobs", get(jobs::list).post(jobs::create))
        .route("/v1/job-runs", get(jobs::history))
        .route(
            "/v1/jobs/{job_id}",
            get(jobs::get).patch(jobs::update).delete(jobs::delete),
        )
        .route("/v1/jobs/{job_id}/runs", get(jobs::runs))
        .route("/v1/jobs/{job_id}/run", post(jobs::run))
        .route("/v1/jobs/{job_id}/cancel", post(jobs::cancel))
        .route("/v1/jobs/{job_id}/runs/{run_id}/stop", post(jobs::stop_run))
        .route("/v1/drafts/resolve", post(queue::resolve_draft))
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
        .route("/v1/admin/usage", get(metrics::admin_usage))
        .route("/v1/metrics", get(metrics::metrics))
        .route("/v1/metrics/prometheus", get(metrics::prometheus))
        .route("/v1/heartbeat", get(metrics::heartbeat))
        .route("/v1/lookup", get(lookup::search).post(lookup::save))
        .route("/v1/search", get(search::search))
        .route("/v1/search/index", post(search::index))
        .route(
            "/v1/conversations/{conversation_id}/compress",
            post(compress::compress),
        )
        .route("/v1/settings", get(settings::get).put(settings::update))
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
        .route("/v1/snapshots/recoveries", get(snapshots::recovery_history))
        .route(
            "/v1/snapshots/{snapshot_id}/restore-preview",
            get(snapshots::preview),
        )
        .route(
            "/v1/snapshots/{snapshot_id}/restore-prepare",
            post(snapshots::prepare),
        )
        .route(
            "/v1/snapshots/{snapshot_id}/files/{index}/download",
            get(snapshots::download),
        )
        .route("/v1/snapshots/{snapshot_id}/diff", get(snapshots::diff))
        .route("/v1/sync", get(sync::sync))
        .route("/v1/audit", get(audit::list))
        .route("/v1/users", get(users::list).post(users::create))
        .route("/v1/users/{user_id}/resources", get(users::resources))
        .route(
            "/v1/users/{user_id}",
            patch(users::update).delete(users::delete),
        )
        .route("/v1/backups", get(backups::list).post(backups::create))
        .route("/v1/backups/{name}/verify", get(backups::verify))
        .route("/v1/notifications", get(notifications::list))
        .route("/v1/notifications/activity", post(notifications::activity))
        .route("/v1/workspace/start", get(start::start))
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
            "/v1/conversations/{conversation_id}/branch-preview",
            get(conversations::branch_preview),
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
            "/v1/conversations/{conversation_id}/queue",
            get(queue::list).post(queue::add).delete(queue::clear),
        )
        .route(
            "/v1/conversations/{conversation_id}/queue/{item_id}",
            patch(queue::edit).delete(queue::withdraw),
        )
        .route(
            "/v1/conversations/{conversation_id}/queue/{item_id}/redirect",
            post(queue::redirect),
        )
        .route(
            "/v1/conversations/{conversation_id}/queue/reorder",
            post(queue::reorder),
        )
        .route(
            "/v1/conversations/{conversation_id}/queue/pause",
            post(queue::pause),
        )
        .route(
            "/v1/conversations/{conversation_id}/queue/resume",
            post(queue::resume),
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
        .route("/v1/executions", get(executions::list))
        .route("/v1/executions/decisions", get(executions::decisions))
        .route("/v1/turns/{turn_id}/execution", get(executions::detail))
        .route(
            "/v1/turns/{turn_id}/execution/replay",
            get(executions::replay),
        )
        .route(
            "/v1/turns/{turn_id}/execution/compare",
            post(executions::compare),
        )
        .route(
            "/v1/turns/{turn_id}/instructions",
            get(instructions::for_turn).post(instructions::add),
        )
        .route(
            "/v1/conversations/{conversation_id}/instructions",
            get(instructions::for_conversation),
        )
        .route("/v1/turns/{turn_id}/cancel", post(turns::cancel))
        .route("/v1/turns/{turn_id}/pause", post(turns::pause))
        .route("/v1/turns/{turn_id}/side", get(side::page).post(side::ask))
        .route("/v1/turns/{turn_id}/review", get(review::page))
        .route("/v1/turns/{turn_id}/review/files/{key}", get(review::file))
        .route(
            "/v1/turns/{turn_id}/review/files/{key}/download",
            get(review::download),
        )
        .route("/v1/turns/{turn_id}/review/accept", post(review::accept))
        .route(
            "/v1/turns/{turn_id}/review/withdraw",
            post(review::withdraw),
        )
        .route("/v1/turns/{turn_id}/review/revise", post(review::revise))
        .route("/v1/turns/{turn_id}/resume", post(turns::resume))
        .route("/v1/stream", get(ws::stream))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
