use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Instant;

use anyhow::Result;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::config::Config;
use crate::db::models::TurnRow;
use crate::db::now_iso;
use crate::events::EventBus;
use crate::services::otel::OtelExporter;

use super::providers::ProviderRouter;
use super::tools::ToolRegistry;
use super::turn::lifecycle::MemorySnapshot;
use super::types::ToolCall;

pub(crate) fn turn_scope(turn: &TurnRow) -> String {
    match turn
        .workspace_subdir
        .as_deref()
        .map(str::trim)
        .map(|value| value.trim_matches('/'))
        .filter(|value| !value.is_empty())
    {
        Some(subdir) => format!("{}/{}", turn.user_id, subdir),
        None => turn.user_id.clone(),
    }
}

pub async fn recover_turns(db: &SqlitePool) -> Result<u64> {
    let now = now_iso();
    crate::db::turns::cancel_pending_approvals_for_live_turns(db).await?;
    let recovered = crate::db::turns::recover_interrupted(db).await?;
    sqlx::query(
        "UPDATE subagent_runs SET status = 'interrupted', finished_at = ? WHERE status NOT IN ('completed','failed','cancelled','interrupted')",
    )
    .bind(&now)
    .execute(db)
    .await?;
    Ok(recovered)
}

pub static TURN_CREATE_LOCK: LazyLock<tokio::sync::Mutex<()>> =
    LazyLock::new(|| tokio::sync::Mutex::new(()));

pub trait TurnQueue: Send + Sync {
    fn enqueue(&self, runtime: &Arc<AgentRuntime>, turn_id: String);
}

pub struct InProcessQueue;

impl TurnQueue for InProcessQueue {
    fn enqueue(&self, runtime: &Arc<AgentRuntime>, turn_id: String) {
        let runtime = runtime.clone();
        tokio::spawn(async move {
            if let Err(error) = runtime.run_turn(&turn_id).await {
                tracing::error!(%error, "turn failed");
            }
        });
    }
}

pub(crate) const MAX_MEMORY_INJECTION_CHARS: usize = 8_000;

pub async fn active_user_turn_count(db: &SqlitePool, user_id: &str) -> Result<i64> {
    Ok(crate::db::turns::count_active_for_user(db, user_id).await?)
}

pub async fn active_turn_id(db: &SqlitePool, conversation_id: &str) -> Result<Option<String>> {
    Ok(crate::db::turns::active_id(db, conversation_id).await?)
}

pub struct AgentRuntime {
    pub db: SqlitePool,
    pub config: Arc<Config>,
    pub bus: EventBus,
    pub providers: Arc<ProviderRouter>,
    pub otel: OtelExporter,
    pub registry: Arc<ToolRegistry>,
    pub(crate) memory_snapshots: tokio::sync::Mutex<HashMap<String, MemorySnapshot>>,
    pub(crate) skill_snapshots: tokio::sync::Mutex<HashMap<String, MemorySnapshot>>,
    pub(crate) goal_notes: tokio::sync::Mutex<HashMap<String, (Instant, String)>>,
    queue: Arc<dyn TurnQueue>,
}

impl AgentRuntime {
    pub fn new(
        db: SqlitePool,
        config: Arc<Config>,
        bus: EventBus,
        providers: Arc<ProviderRouter>,
        otel: OtelExporter,
        registry: Arc<ToolRegistry>,
    ) -> Arc<Self> {
        Self::with_queue(
            db,
            config,
            bus,
            providers,
            otel,
            registry,
            Arc::new(InProcessQueue),
        )
    }

    pub fn with_queue(
        db: SqlitePool,
        config: Arc<Config>,
        bus: EventBus,
        providers: Arc<ProviderRouter>,
        otel: OtelExporter,
        registry: Arc<ToolRegistry>,
        queue: Arc<dyn TurnQueue>,
    ) -> Arc<Self> {
        Arc::new(Self {
            db,
            config,
            bus,
            providers,
            otel,
            registry,
            memory_snapshots: tokio::sync::Mutex::new(HashMap::new()),
            skill_snapshots: tokio::sync::Mutex::new(HashMap::new()),
            goal_notes: tokio::sync::Mutex::new(HashMap::new()),
            queue,
        })
    }

    pub fn start_turn(self: &Arc<Self>, turn_id: String) {
        self.queue.enqueue(self, turn_id);
    }

    pub async fn expire_approvals(&self) -> Result<()> {
        let now = now_iso();
        let expired_turns: Vec<(String,)> = sqlx::query_as(
            "SELECT DISTINCT turn_id FROM approvals WHERE status = 'pending' AND expires_at < ?",
        )
        .bind(&now)
        .fetch_all(&self.db)
        .await?;
        if expired_turns.is_empty() {
            return Ok(());
        }
        sqlx::query(
            "UPDATE approvals SET status = 'expired' WHERE status = 'pending' AND expires_at < ?",
        )
        .bind(&now)
        .execute(&self.db)
        .await?;
        for (turn_id,) in expired_turns {
            self.resume_turn(&turn_id).await?;
        }
        Ok(())
    }
}

pub(crate) fn is_unattended_origin(origin: &str) -> bool {
    matches!(origin, "job" | "webhook" | "heartbeat" | "openai_api")
}

pub(crate) fn edited_paths(call: &ToolCall) -> Vec<String> {
    let path = |key: &str| {
        call.arguments
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    match call.name.as_str() {
        "write_file" | "patch" | "delete_file" | "make_dir" => path("path").into_iter().collect(),
        "move_file" => [path("from"), path("to")].into_iter().flatten().collect(),
        "skill_manage" => {
            let action = call
                .arguments
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !["create", "update", "delete", "write_file", "delete_file"].contains(&action) {
                return vec![];
            }
            let name = call
                .arguments
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let suffix = path("path").unwrap_or_default();
            vec![format!("skill:{name}:{suffix}")]
        }
        "execute_code" => call
            .arguments
            .get("edits")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        _ => vec![],
    }
}

pub(crate) fn push_reasoning_block(reasoning: &mut Vec<Value>, value: Value) {
    let is_delta = value.get("delta").and_then(Value::as_bool).unwrap_or(false);
    if !is_delta {
        reasoning.push(value);
        return;
    }
    let Some(text) = value.get("text").and_then(Value::as_str) else {
        return;
    };
    if text.is_empty() {
        return;
    }
    if let Some(last) = reasoning.last_mut() {
        if last.get("type").and_then(Value::as_str) == Some("reasoning") {
            if let Some(object) = last.as_object_mut() {
                let existing = object
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                object.insert("text".into(), Value::String(format!("{existing}{text}")));
                return;
            }
        }
    }
    reasoning.push(json!({"type": "reasoning", "text": text}));
}

pub(crate) fn result_edited_paths(result: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<Value>(result) else {
        return vec![];
    };
    value
        .get("edited_paths")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

impl crate::agent::tools::ToolHost for AgentRuntime {
    fn providers(&self) -> Arc<ProviderRouter> {
        self.providers.clone()
    }

    fn run_subagent_tasks(
        self: Arc<Self>,
        call: crate::agent::tools::SubagentCall,
    ) -> crate::agent::tools::BoxFuture<
        'static,
        Result<
            Vec<
                Result<
                    crate::services::subagents::SubagentResult,
                    crate::services::subagents::SubagentError,
                >,
            >,
            crate::services::subagents::SubagentError,
        >,
    > {
        Box::pin(async move {
            crate::services::subagents::run_tasks(
                &self,
                &self.db,
                &call.tasks,
                crate::services::subagents::ParentScope {
                    parent_conversation_id: call.parent_conversation_id.as_deref(),
                    parent_turn_id: call.parent_turn_id.as_deref(),
                    user_id: &call.user_id,
                    bot_id: &call.bot_id,
                },
                call.background,
            )
            .await
        })
    }

    fn run_subagent(
        self: Arc<Self>,
        call: crate::agent::tools::SubagentCall,
    ) -> crate::agent::tools::BoxFuture<
        'static,
        Result<
            crate::services::subagents::SubagentResult,
            crate::services::subagents::SubagentError,
        >,
    > {
        Box::pin(async move {
            if call.background {
                crate::services::subagents::start_background_subagent(
                    &self,
                    &self.db,
                    &call.goal,
                    crate::services::subagents::ParentScope {
                        parent_conversation_id: call.parent_conversation_id.as_deref(),
                        parent_turn_id: call.parent_turn_id.as_deref(),
                        user_id: &call.user_id,
                        bot_id: &call.bot_id,
                    },
                    call.output_schema.as_ref(),
                )
                .await
            } else {
                crate::services::subagents::run_subagent(
                    &self,
                    &self.db,
                    &call.goal,
                    crate::services::subagents::ParentScope {
                        parent_conversation_id: call.parent_conversation_id.as_deref(),
                        parent_turn_id: call.parent_turn_id.as_deref(),
                        user_id: &call.user_id,
                        bot_id: &call.bot_id,
                    },
                    call.output_schema.as_ref(),
                )
                .await
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::policy::tool_permitted;
    use crate::agent::turn::lifecycle::{
        SmartVerdict, compression_split, model_for_provider, parse_pending_state,
        parse_smart_verdict, strip_images,
    };
    use crate::agent::types::ImageInput;
    use crate::agent::types::Message;

    #[test]
    fn reasoning_deltas_merge_into_one_block() {
        let mut reasoning = vec![];
        push_reasoning_block(
            &mut reasoning,
            json!({"type": "reasoning", "text": "The sky ", "delta": true}),
        );
        push_reasoning_block(
            &mut reasoning,
            json!({"type": "reasoning", "text": "is blue.", "delta": true}),
        );
        assert_eq!(
            reasoning,
            vec![json!({"type": "reasoning", "text": "The sky is blue."})]
        );
    }

    #[test]
    fn legacy_pending_calls_are_fail_closed() {
        let raw = json!([{
            "id": "call_1",
            "name": "shell",
            "arguments": {"command": "echo hi"},
            "raw_arguments": "{\"command\":\"echo hi\"}"
        }])
        .to_string();
        let parsed = parse_pending_state(Some(&raw)).unwrap();
        assert_eq!(parsed.calls.len(), 1);
        assert!(parsed.auto.is_empty());
        assert!(parsed.blocked.is_empty());
    }

    #[test]
    fn pending_meta_preserves_auto_and_blocked_calls() {
        let raw = json!({
            "calls": [
                {"id": "auto", "name": "shell", "arguments": {}, "raw_arguments": "{}"},
                {"id": "blocked", "name": "shell", "arguments": {}, "raw_arguments": "{}"}
            ],
            "auto": ["auto"],
            "blocked": {"blocked": "hook denied"}
        })
        .to_string();
        let parsed = parse_pending_state(Some(&raw)).unwrap();
        assert_eq!(parsed.calls.len(), 2);
        assert!(parsed.auto.contains("auto"));
        assert_eq!(parsed.blocked["blocked"], "hook denied");
    }

    #[test]
    fn complete_reasoning_blocks_stay_separate() {
        let mut reasoning = vec![];
        push_reasoning_block(
            &mut reasoning,
            json!({"type": "thinking", "thinking": "first"}),
        );
        push_reasoning_block(
            &mut reasoning,
            json!({"type": "thinking", "thinking": "second"}),
        );
        assert_eq!(reasoning.len(), 2);
    }

    #[test]
    fn tool_allowlist_supports_exact_and_wildcard_names() {
        let allowed = vec!["read_file".to_string(), "mcp__mail__*".to_string()];
        assert!(tool_permitted("read_file", &allowed, &[]));
        assert!(tool_permitted("mcp__mail__send", &allowed, &[]));
        assert!(!tool_permitted("shell", &allowed, &[]));
    }

    #[test]
    fn disabled_tools_win_over_allowlist() {
        let allowed = vec!["*".to_string()];
        let disabled = vec!["shell".to_string(), "mcp__files__*".to_string()];
        assert!(!tool_permitted("shell", &allowed, &disabled));
        assert!(!tool_permitted("mcp__files__read", &allowed, &disabled));
        assert!(tool_permitted("read_file", &allowed, &disabled));
    }

    #[test]
    fn unsupported_image_models_get_an_omission_note() {
        let mut messages = vec![Message::system("system"), Message::user("look")];
        messages[1].images.push(ImageInput {
            mime: "image/png".into(),
            data_base64: "aGVsbG8=".into(),
        });
        assert_eq!(strip_images(&mut messages), 1);
        assert!(messages[1].images.is_empty());
        assert!(
            messages[1]
                .content
                .contains("1 image attachment(s) were omitted")
        );

        let mut text_only = vec![Message::user("hello")];
        assert_eq!(strip_images(&mut text_only), 0);
        assert_eq!(text_only[0].content, "hello");
    }

    #[test]
    fn execute_code_results_contribute_edited_paths() {
        let result = json!({"stdout": "", "edited_paths": ["src/a.rs", " ", "src/b.rs"]});
        assert_eq!(
            result_edited_paths(&result.to_string()),
            vec!["src/a.rs".to_string(), "src/b.rs".to_string()]
        );
        assert!(result_edited_paths("not json").is_empty());
        assert!(result_edited_paths(r#"{"stdout":"ok"}"#).is_empty());
    }

    #[test]
    fn empty_allowlist_permits_everything() {
        assert!(tool_permitted("browser", &[], &[]));
    }

    #[test]
    fn compression_uses_token_budget_not_message_count() {
        let rows: Vec<(i64, String, String)> = (0..10)
            .map(|index| (index, "user".to_string(), "a".repeat(400)))
            .collect();
        let (split, keep, through_seq) = compression_split(&rows, 1_000).unwrap();
        assert_eq!(split, 6);
        assert_eq!(keep, 4);
        assert_eq!(through_seq, 5);

        let small: Vec<(i64, String, String)> = (0..4)
            .map(|index| (index, "user".to_string(), "a".repeat(400)))
            .collect();
        assert!(compression_split(&small, 1_000).is_none());
    }

    #[test]
    fn fallback_providers_use_their_own_model_defaults() {
        assert_eq!(
            model_for_provider(
                "openai",
                "anthropic",
                "custom-model",
                "gpt-4o-mini",
                "gpt-5",
                "claude-sonnet-5-5"
            ),
            "claude-sonnet-5-5"
        );
        assert_eq!(
            model_for_provider(
                "openai",
                "openai",
                "custom-model",
                "gpt-4o-mini",
                "gpt-5",
                "claude-sonnet-5-5"
            ),
            "custom-model"
        );
        assert_eq!(
            model_for_provider(
                "anthropic",
                "openai_responses",
                "claude-sonnet-5-5",
                "gpt-4o-mini",
                "gpt-5",
                "claude-sonnet-5-5"
            ),
            "gpt-5"
        );
        assert_eq!(
            model_for_provider(
                "anthropic",
                "mock",
                "claude-sonnet-5-5",
                "gpt-4o-mini",
                "gpt-5",
                "claude-sonnet-5-5"
            ),
            "mock-1"
        );
    }

    #[test]
    fn unattended_origins_include_jobs_webhooks_and_heartbeats() {
        assert!(is_unattended_origin("job"));
        assert!(is_unattended_origin("webhook"));
        assert!(is_unattended_origin("heartbeat"));
        assert!(is_unattended_origin("openai_api"));
        assert!(!is_unattended_origin("interactive"));
        assert!(!is_unattended_origin("subagent"));
    }

    #[test]
    fn smart_verdict_parsing_fails_closed() {
        assert_eq!(parse_smart_verdict("ALLOW"), SmartVerdict::Allow);
        assert_eq!(parse_smart_verdict("allow."), SmartVerdict::Allow);
        assert_eq!(parse_smart_verdict("DENY\n"), SmartVerdict::Deny);
        assert_eq!(parse_smart_verdict("I think allow"), SmartVerdict::Ask);
        assert_eq!(parse_smart_verdict(""), SmartVerdict::Ask);
    }

    #[tokio::test]
    async fn start_turn_goes_through_the_injected_queue() {
        use std::sync::Mutex as StdMutex;

        #[derive(Default)]
        struct RecordingQueue {
            seen: StdMutex<Vec<String>>,
        }
        impl TurnQueue for RecordingQueue {
            fn enqueue(&self, _runtime: &Arc<AgentRuntime>, turn_id: String) {
                self.seen.lock().unwrap().push(turn_id);
            }
        }

        let dir = tempfile::TempDir::new().unwrap();
        let config = Arc::new(crate::config::Config::build(dir.path().to_path_buf()).unwrap());
        let db = crate::db::connect(&config).await.unwrap();
        let queue = Arc::new(RecordingQueue::default());
        let runtime = AgentRuntime::with_queue(
            db.clone(),
            config.clone(),
            crate::events::EventBus::new(),
            crate::agent::providers::ProviderRouter::new(&config),
            crate::services::otel::OtelExporter::new(&config),
            Arc::new(crate::agent::tools::ToolRegistry::new(
                crate::agent::tools::ToolContext {
                    config: config.clone(),
                    db: db.clone(),
                    executor: crate::agent::executor_client::ExecutorClient::new(&config),
                    memory: crate::services::memory::MemoryStore::new(config.memory_path(), None),
                    skills: crate::services::skills::SkillStore::new(config.skills_dir()),
                    mcp: crate::services::mcp::McpHub::new(
                        db.clone(),
                        crate::services::secrets::SecretStore::new(db.clone(), None, None),
                        crate::agent::executor_client::ExecutorClient::new(&config),
                    ),
                },
            )),
            queue.clone(),
        );

        runtime.start_turn("turn-abc".into());
        assert_eq!(queue.seen.lock().unwrap().as_slice(), ["turn-abc"]);
    }
}
