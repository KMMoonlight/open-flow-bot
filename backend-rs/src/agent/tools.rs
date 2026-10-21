use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

use crate::config::Config;
use crate::db::now_iso;
use crate::services::audit;
use crate::services::documents;
use crate::services::injection;
use crate::services::jobs::{self, JobChanges};
use crate::services::mcp::{McpHub, McpTool};
use crate::services::memories::MemoryService;
use crate::services::memory::MemoryStore;
use crate::services::scheduler::Scheduler;
use crate::services::skills::SkillStore;
use crate::services::subagents;

use super::executor_client::ExecutorClient;
use super::runtime::AgentRuntime;
use super::types::ToolCall;
use tokio::sync::OnceCell;

const IMAGE_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
const MAX_VIEW_IMAGE_BYTES: usize = 5 * 1024 * 1024;

#[derive(Clone)]
pub struct ToolContext {
    pub config: Arc<Config>,
    pub db: SqlitePool,
    pub executor: ExecutorClient,
    pub memory: MemoryStore,
    pub skills: SkillStore,
    pub mcp: McpHub,
}

#[derive(Clone, Debug, Default)]
pub struct ToolCallContext {
    pub conversation_id: String,
    pub turn_id: String,
    pub user_id: String,
    pub bot_id: String,
    /// Workspace-relative directory for this turn. Subagents running in an
    /// isolated git worktree set this to `.worktrees/<name>` so every
    /// executor path resolves there instead of the shared workspace root.
    pub workspace_subdir: Option<String>,
}

impl ToolCallContext {
    pub fn executor_scope(&self) -> String {
        match self
            .workspace_subdir
            .as_deref()
            .map(str::trim)
            .map(|value| value.trim_matches('/'))
            .filter(|value| !value.is_empty())
        {
            Some(subdir) => format!("{}/{}", self.user_id, subdir),
            None => self.user_id.clone(),
        }
    }
}

#[derive(Clone)]
pub struct ToolRegistry {
    context: ToolContext,
    runtime: Arc<OnceCell<Arc<AgentRuntime>>>,
    scheduler: Arc<OnceCell<Arc<Scheduler>>>,
}

impl ToolRegistry {
    pub fn new(context: ToolContext) -> Self {
        Self {
            context,
            runtime: Arc::new(OnceCell::new()),
            scheduler: Arc::new(OnceCell::new()),
        }
    }

    pub fn attach_runtime(&self, runtime: Arc<AgentRuntime>) {
        let _ = self.runtime.set(runtime);
    }

    pub fn executor(&self) -> &ExecutorClient {
        &self.context.executor
    }

    pub fn attach_scheduler(&self, scheduler: Arc<Scheduler>) {
        let _ = self.scheduler.set(scheduler);
    }

    pub fn schemas(&self, user_id: &str) -> Vec<Value> {
        let mut schemas = vec![
            json!({
                "type": "function",
                "function": {
                    "name": "shell",
                    "description": "Run a shell command inside the agent workspace. Use for inspecting files, running scripts and installing packages. Destructive commands require user approval.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "command": {"type": "string"},
                            "cwd": {"type": "string", "description": "Working directory relative to /workspace."},
                            "timeout": {"type": "integer", "description": "Seconds before the process is killed (1-300)."}
                        },
                        "required": ["command"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "process",
                    "description": "Start and manage background processes in the workspace, for example a dev server or a long build. start returns an id; status reads the last 200KB of output, wait blocks until exit (or timeout), write sends text to stdin, and kill stops it.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["start", "status", "list", "wait", "write", "kill"]},
                            "command": {"type": "string", "description": "Shell command for start."},
                            "cwd": {"type": "string", "description": "Working directory for start, relative to /workspace."},
                            "id": {"type": "string", "description": "Process id for status, wait, write or kill."},
                            "timeout": {"type": "integer", "description": "Seconds to wait for wait (1-300, default 30)."},
                            "data": {"type": "string", "description": "Raw text to write to the process stdin (max 64KB)."}
                        },
                        "required": ["action"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "read_file",
                    "description": "Read a text file from the workspace.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string"},
                            "offset": {"type": "integer", "description": "Line offset, 0-based."},
                            "limit": {"type": "integer", "description": "Max characters."}
                        },
                        "required": ["path"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "write_file",
                    "description": "Create or overwrite a file in the workspace.",
                    "parameters": {
                        "type": "object",
                        "properties": {"path": {"type": "string"}, "content": {"type": "string"}},
                        "required": ["path", "content"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "patch",
                    "description": "Replace one exact substring in a workspace file.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string"},
                            "old": {"type": "string"},
                            "new": {"type": "string"}
                        },
                        "required": ["path", "old", "new"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "delete_file",
                    "description": "Permanently delete a file or directory tree inside the workspace. A snapshot is taken first so the change can be restored. Requires approval.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string", "description": "Path relative to /workspace. Scope roots cannot be deleted."}
                        },
                        "required": ["path"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "move_file",
                    "description": "Move or rename a workspace file or directory. Missing parent directories are created. Requires approval.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "from": {"type": "string", "description": "Existing path relative to /workspace."},
                            "to": {"type": "string", "description": "Destination path relative to /workspace; overwrites an existing file."}
                        },
                        "required": ["from", "to"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "make_dir",
                    "description": "Create a directory (and any missing parents) in the workspace.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string", "description": "Directory path relative to /workspace."}
                        },
                        "required": ["path"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "send_file",
                    "description": "Deliver a workspace file to the user as a chat attachment. Use this for reports, images and other generated artifacts instead of only printing a path.",
                    "parameters": {
                        "type": "object",
                        "properties": {"path": {"type": "string"}},
                        "required": ["path"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "view_image",
                    "description": "View an image (PNG/JPEG/WebP/GIF) from the workspace or an uploaded/generated file. Use this to inspect browser screenshots, photos, charts or design files. The image is attached to the tool result so you can see it.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string", "description": "Image path relative to the workspace."},
                            "file_id": {"type": "string", "description": "ID of an uploaded or generated file, such as the file returned by a browser screenshot. Use this instead of path."}
                        },
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "list_dir",
                    "description": "List files and directories under a workspace path.",
                    "parameters": {
                        "type": "object",
                        "properties": {"path": {"type": "string"}},
                        "required": [],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "session_search",
                    "description": "Search this bot's past conversations for a phrase. Use when the user refers to something discussed earlier or you need to recover context that was compacted away.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "query": {"type": "string", "description": "At least 2 characters."},
                            "limit": {"type": "integer", "description": "1-50, defaults to 10."}
                        },
                        "required": ["query"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "grep",
                    "description": "Search file contents recursively in the workspace. Skips .git, node_modules, target and other build directories; skips binary files.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "pattern": {"type": "string", "description": "Literal text, or a regex when regex=true."},
                            "path": {"type": "string", "description": "File or directory relative to /workspace; defaults to the workspace root."},
                            "regex": {"type": "boolean", "description": "Treat pattern as a regular expression."},
                            "glob": {"type": "string", "description": "Only search files whose relative path matches this glob, e.g. **/*.rs."},
                            "case_sensitive": {"type": "boolean", "description": "Defaults to true."},
                            "max_results": {"type": "integer", "description": "1-500, defaults to 100."}
                        },
                        "required": ["pattern"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "glob",
                    "description": "List workspace files whose relative path matches a glob pattern (supports *, ? and **).",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "pattern": {"type": "string"},
                            "path": {"type": "string", "description": "Directory to search under; defaults to the workspace root."},
                            "max_results": {"type": "integer", "description": "1-1000, defaults to 200."}
                        },
                        "required": ["pattern"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "web_search",
                    "description": "Search the web through the configured SearXNG instance.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "query": {"type": "string"},
                            "count": {"type": "integer", "description": "1-10 results."}
                        },
                        "required": ["query"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "web_extract",
                    "description": "Fetch a public web page and return its readable text.",
                    "parameters": {
                        "type": "object",
                        "properties": {"url": {"type": "string"}},
                        "required": ["url"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "skills_list",
                    "description": "List skills available to this agent.",
                    "parameters": {"type": "object", "properties": {}, "additionalProperties": false}
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "skill_view",
                    "description": "Read a skill's SKILL.md, or one supplementary file inside its directory (e.g. references/api.md).",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "name": {"type": "string"},
                            "path": {"type": "string", "description": "Optional file path relative to the skill directory; omit to read SKILL.md."}
                        },
                        "required": ["name"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "skill_manage",
                    "description": "Create, update or delete a skill (SKILL.md), or write/delete supplementary files such as references/api.md inside a skill directory.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["create", "update", "delete", "write_file", "delete_file"]},
                            "name": {"type": "string"},
                            "description": {"type": "string"},
                            "content": {"type": "string"},
                            "path": {"type": "string", "description": "Required for write_file/delete_file: a normal relative path inside the skill directory. SKILL.md must be edited with create/update."},
                            "pinned": {"type": "boolean", "description": "Protect this skill from the curator."}
                        },
                        "required": ["action", "name"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "cronjob",
                    "description": "Create and manage scheduled tasks for this bot. Jobs run a prompt in a fresh conversation, can attach skills, and support cron expressions, 'every 2h', 'in 30m' or 'at <ISO time>'. Actions: create, list, get, update, pause, resume, run, runs, remove.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["create", "list", "get", "update", "pause", "resume", "run", "runs", "remove"]},
                            "job_id": {"type": "string"},
                            "name": {"type": "string", "description": "Job name; defaults to the first line of prompt."},
                            "schedule": {"type": "string", "description": "Cron expression, 'every 2h', 'in 30m' or 'at 2026-11-01T09:00'."},
                            "prompt": {"type": "string"},
                            "timezone": {"type": "string", "description": "IANA timezone for schedules; defaults to UTC."},
                            "skills": {"type": "array", "items": {"type": "string"}, "description": "Skill names attached to each run."},
                            "enabled": {"type": "boolean"},
                            "max_retries": {"type": "integer"},
                            "retry_backoff_seconds": {"type": "integer"},
                            "catch_up_max": {"type": "integer", "description": "Run up to this many missed occurrences after downtime; 0 disables catch-up."}
                        },
                        "required": ["action"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "subagent",
                    "description": "Delegate a self-contained goal to a child agent with its own conversation. By default the call waits and returns the child's final answer. Set background=true to return immediately with a run id that can be checked with subagent_status. Pass output_schema to require a validated JSON result. Pass `tasks` (max 10) to delegate a batch concurrently; omit `goal` in that case.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "goal": {"type": "string", "description": "Single goal. Omit when using tasks."},
                            "background": {"type": "boolean", "description": "Run the child without blocking this turn."},
                            "output_schema": {
                                "type": "object",
                                "description": "Optional JSON Schema for the child's final answer. Supported: type, enum, required, properties, additionalProperties (boolean), items. The result is returned as output_json; a mismatch fails the run with an error."
                            },
                            "tasks": {
                                "type": "array",
                                "maxItems": 10,
                                "description": "Batch of goals run concurrently. Returns {results: [...]} in input order.",
                                "items": {
                                    "type": "object",
                                    "required": ["goal"],
                                    "properties": {
                                        "goal": {"type": "string"},
                                        "context": {"type": "string", "description": "Optional background material appended to the child's goal."},
                                        "output_schema": {"type": "object", "description": "Per-task JSON Schema for structured output."}
                                    },
                                    "additionalProperties": false
                                }
                            }
                        },
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "subagent_status",
                    "description": "Check background subagent runs. Pass run_id for one run, or omit it to list recent runs for this bot.",
                    "parameters": {
                        "type": "object",
                        "properties": {"run_id": {"type": "string"}},
                        "required": [],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "memory",
                    "description": "Manage long-term memory entries: add, list, patch (correct the first entry containing a substring) or remove.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["add", "list", "patch", "remove"]},
                            "content": {"type": "string"},
                            "substring": {"type": "string", "description": "Substring used to locate an entry for patch or remove."}
                        },
                        "required": ["action"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "todo",
                    "description": "Maintain a short task list for the current conversation. Add items before starting a multi-step task, mark them in_progress/completed as you go, and list them to recover state.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["add", "list", "update", "remove", "clear"]},
                            "id": {"type": "string", "description": "Todo id for update or remove."},
                            "content": {"type": "string", "description": "Task text for add or update."},
                            "status": {"type": "string", "enum": ["pending", "in_progress", "completed"], "description": "New status for update."}
                        },
                        "required": ["action"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "goal",
                    "description": "Create and manage persistent goals for this conversation. Goals are announced to the agent once when the active set changes, so keep them short and outcome-oriented.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["create", "list", "update", "remove"]},
                            "goal_id": {"type": "string", "description": "Goal id for update or remove."},
                            "objective": {"type": "string", "description": "Goal text for create or update (max 4000 chars)."},
                            "status": {"type": "string", "enum": ["active", "paused", "completed", "cancelled"], "description": "New status for update."}
                        },
                        "required": ["action"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "ask_user",
                    "description": "Ask the user a clarification question and wait for the answer. Use when a required detail is missing or several interpretations are possible. Do not use for confirmation of a tool call; that is handled by approvals.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "question": {"type": "string", "description": "The question to ask."},
                            "options": {
                                "type": "array",
                                "items": {"type": "string"},
                                "description": "Optional short answers the user can pick from."
                            }
                        },
                        "required": ["question"],
                        "additionalProperties": false
                    }
                }
            }),
        ];
        if self.context.config.browser_enabled {
            schemas.push(json!({
                "type": "function",
                "function": {
                    "name": "browser",
                    "description": "Control a persistent headless browser for this conversation. State (cookies, tabs and the current page) persists across calls. Navigate with open/back/forward, inspect with snapshot/console/get_images, interact with click/type/press/scroll, capture with screenshot/download, and manage tabs.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["open", "back", "forward", "snapshot", "click", "type", "press", "scroll", "console", "get_images", "screenshot", "download", "tabs", "tab_new", "tab_switch", "tab_close", "close"]},
                            "url": {"type": "string", "description": "http(s) URL for open or tab_new."},
                            "selector": {"type": "string", "description": "CSS selector for click, type or download."},
                            "text": {"type": "string", "description": "Text to fill for type."},
                            "submit": {"type": "boolean", "description": "Press Enter after typing."},
                            "key": {"type": "string", "description": "Keyboard key for press, e.g. Enter, Tab or Control+A."},
                            "direction": {"type": "string", "enum": ["up", "down"], "description": "Scroll direction."},
                            "amount": {"type": "integer", "description": "Scroll distance in pixels (1-20000, default 600)."},
                            "limit": {"type": "integer", "description": "Maximum console entries or images to return."},
                            "full_page": {"type": "boolean", "description": "Capture the full page for screenshot."},
                            "format": {"type": "string", "enum": ["text", "html"], "description": "Snapshot format; defaults to text."},
                            "index": {"type": "integer", "description": "Tab index for tab_switch/tab_close."},
                            "wait_ms": {"type": "integer", "description": "Extra wait after open, 0-10000 ms."}
                        },
                        "required": ["action"],
                        "additionalProperties": false
                    }
                }
            }));
        }
        let mcp_schemas = self.context.mcp.schemas(user_id);
        if self.context.config.tool_search_enabled && !mcp_schemas.is_empty() {
            // Progressive disclosure: keep the provider request small when
            // many MCP tools are configured. The model searches for a tool,
            // loads its schema, then invokes it through the bridge; the
            // runtime expands tool_call into real calls before approval and
            // execution, so the wrapper cannot bypass policy.
            schemas.push(json!({
                "type": "function",
                "function": {
                    "name": "tool_search",
                    "description": "Search deferred MCP tools by name, server or description. MCP tool schemas are not loaded by default; search here, inspect matches with tool_describe, then invoke them with tool_call.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "query": {"type": "string", "description": "Words to match against tool names, servers and descriptions."},
                            "limit": {"type": "integer", "description": "Maximum results (1-25, default 5)."}
                        },
                        "required": ["query"],
                        "additionalProperties": false
                    }
                }
            }));
            schemas.push(json!({
                "type": "function",
                "function": {
                    "name": "tool_describe",
                    "description": "Load the full JSON schema for one or more deferred MCP tools returned by tool_search.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "names": {
                                "type": "array",
                                "items": {"type": "string"},
                                "maxItems": 25,
                                "description": "Exposed MCP tool names, for example mcp__server__tool."
                            }
                        },
                        "required": ["names"],
                        "additionalProperties": false
                    }
                }
            }));
            schemas.push(json!({
                "type": "function",
                "function": {
                    "name": "tool_call",
                    "description": "Invoke one or more deferred MCP tools. Each entry names a tool returned by tool_search or tool_describe. Calls still pass through the normal approval and bot allowlist checks.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "calls": {
                                "type": "array",
                                "maxItems": 10,
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "name": {"type": "string"},
                                        "arguments": {"type": "object"}
                                    },
                                    "required": ["name"],
                                    "additionalProperties": false
                                }
                            }
                        },
                        "required": ["calls"],
                        "additionalProperties": false
                    }
                }
            }));
        } else {
            schemas.extend(mcp_schemas);
        }
        schemas
    }

    pub async fn execute(&self, name: &str, arguments: &Value) -> String {
        self.execute_in_context(name, arguments, &ToolCallContext::default())
            .await
    }

    pub async fn execute_in_context(
        &self,
        name: &str,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> String {
        if name.starts_with("mcp__") {
            return match self
                .context
                .mcp
                .call(&context.user_id, name, arguments)
                .await
            {
                Ok(value) => value.to_string(),
                Err(error) => json!({"error": error}).to_string(),
            };
        }
        let result = match name {
            "shell" => self.shell(arguments, context).await,
            "process" => self.process(arguments, context).await,
            "read_file" => self.read_file(arguments, context).await,
            "write_file" => self.write_file(arguments, context).await,
            "patch" => self.patch(arguments, context).await,
            "delete_file" => self.delete_file(arguments, context).await,
            "move_file" => self.move_file(arguments, context).await,
            "make_dir" => self.make_dir(arguments, context).await,
            "list_dir" => self.list_dir(arguments, context).await,
            "send_file" => self.send_file(arguments, context).await,
            "view_image" => self.view_image(arguments, context).await,
            "session_search" => self.session_search(arguments, context).await,
            "grep" => self.grep(arguments, context).await,
            "glob" => self.glob(arguments, context).await,
            "web_search" => self.web_search(arguments).await,
            "web_extract" => self.web_extract(arguments).await,
            "skills_list" => self.skills_list(context).await,
            "skill_view" => self.skill_view(arguments, context).await,
            "skill_manage" => self.skill_manage(arguments, context).await,
            "cronjob" => self.cronjob(arguments, context).await,
            "subagent" => self.subagent(arguments, context).await,
            "subagent_status" => self.subagent_status(arguments, context).await,
            "memory" => self.memory(arguments, context).await,
            "todo" => self.todo(arguments, context).await,
            "goal" => self.goal(arguments, context).await,
            "tool_search" => self.tool_search(arguments, context).await,
            "tool_describe" => self.tool_describe(arguments, context).await,
            // Valid bridge calls are expanded into their concrete tool calls
            // by the runtime before this point. Reaching here means the
            // wrapper was malformed or used outside a turn, so refuse instead
            // of executing nested calls without approval.
            "tool_call" => Err("tool_call must contain a valid calls list of MCP tools".into()),
            // ask_user is resolved by the runtime when the answer arrives; it
            // must never fall through to direct execution.
            "ask_user" => Err("ask_user must be resolved through the approval flow".into()),
            "browser" => self.browser(arguments, context).await,
            other => Err(format!("unknown tool: {other}")),
        };
        match result {
            Ok(value) => value.to_string(),
            Err(error) => json!({"error": error}).to_string(),
        }
    }

    /// Search deferred MCP tool metadata. All query terms must match the
    /// exposed name, server name or description; results are ordered by
    /// relevance and truncated so a broad query cannot flood the context.
    async fn tool_search(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let query = arguments
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if query.chars().count() > 200 {
            return Err("query is too long".into());
        }
        let limit = arguments
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(5)
            .clamp(1, 25) as usize;
        let terms = search_terms(query);
        let mut scored: Vec<(i64, McpTool)> = vec![];
        for tool in self.context.mcp.tools(&context.user_id).await {
            let score = tool_search_score(&tool, &terms);
            if score > 0 {
                scored.push((score, tool));
            }
        }
        scored.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| left.1.exposed_name.cmp(&right.1.exposed_name))
        });
        let total = scored.len();
        let tools: Vec<Value> = scored
            .into_iter()
            .take(limit)
            .map(|(_, tool)| {
                json!({
                    "name": tool.exposed_name,
                    "server": tool.server_name,
                    "description": tool.description.chars().take(300).collect::<String>(),
                })
            })
            .collect();
        Ok(json!({"tools": tools, "total": total, "limit": limit}))
    }

    /// Return the full function schemas for named deferred MCP tools.
    async fn tool_describe(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let names = arguments
            .get("names")
            .and_then(Value::as_array)
            .ok_or("names must be a list of tool names")?;
        if names.is_empty() {
            return Err("names must not be empty".into());
        }
        if names.len() > 25 {
            return Err("at most 25 tools can be described at once".into());
        }
        let tools = self.context.mcp.tools(&context.user_id).await;
        let mut found = vec![];
        let mut missing = vec![];
        for name in names {
            let name = name
                .as_str()
                .ok_or("names must be a list of strings")?
                .trim();
            match tools.iter().find(|tool| tool.exposed_name == name) {
                Some(tool) => found.push(json!({
                    "type": "function",
                    "function": {
                        "name": tool.exposed_name,
                        "description": format!("[MCP:{}] {}", tool.server_name, tool.description),
                        "parameters": tool.input_schema,
                    }
                })),
                None => missing.push(name.to_string()),
            }
        }
        Ok(json!({"tools": found, "missing": missing}))
    }

    /// Rewrite `tool_call` bridge wrappers into the concrete MCP calls they
    /// name. This runs before the assistant message is persisted, so approval
    /// decisions, bot allowlists, hardline checks and audit all see the real
    /// tool instead of an opaque wrapper. Malformed wrappers are left in
    /// place; executing one returns an error and has no side effects.
    pub fn expand_bridge_calls(&self, user_id: &str, calls: &mut Vec<ToolCall>) -> usize {
        if !calls.iter().any(|call| call.name == "tool_call") {
            return 0;
        }
        let known: std::collections::HashSet<String> = self
            .context
            .mcp
            .cached_tools(user_id)
            .into_iter()
            .map(|tool| tool.exposed_name)
            .collect();
        let mut expanded = Vec::with_capacity(calls.len());
        let mut bridge_count = 0;
        for call in calls.drain(..) {
            if call.name != "tool_call" {
                expanded.push(call);
                continue;
            }
            let entries = call
                .arguments
                .get("calls")
                .and_then(Value::as_array)
                .filter(|entries| !entries.is_empty() && entries.len() <= 10);
            let Some(entries) = entries else {
                expanded.push(call);
                continue;
            };
            let mut inner = Vec::with_capacity(entries.len());
            let mut valid = true;
            for entry in entries {
                let name = entry
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !known.contains(name) {
                    valid = false;
                    break;
                }
                let arguments = match entry.get("arguments") {
                    Some(value) if value.is_object() => value.clone(),
                    None => json!({}),
                    _ => {
                        valid = false;
                        break;
                    }
                };
                inner.push(ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: name.to_string(),
                    raw_arguments: arguments.to_string(),
                    arguments,
                });
            }
            if valid {
                bridge_count += 1;
                expanded.extend(inner);
            } else {
                expanded.push(call);
            }
        }
        *calls = expanded;
        bridge_count
    }

    async fn browser(&self, arguments: &Value, context: &ToolCallContext) -> Result<Value, String> {
        if !self.context.config.browser_enabled {
            return Err("browser is disabled; set BROWSER_ENABLED=1".into());
        }
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let session = context.conversation_id.trim();
        if session.is_empty() {
            return Err("browser requires an active conversation".into());
        }
        let mut payload = json!({"action": action, "session": session});
        match action {
            "open" => {
                let url = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if url.is_empty() {
                    return Err("url is required".into());
                }
                let parsed =
                    reqwest::Url::parse(url).map_err(|_| "url must be http(s)".to_string())?;
                ensure_public_url(
                    &parsed,
                    self.context.config.allow_private_urls,
                    &self.context.config.web_blocklist,
                )
                .await?;
                payload["url"] = json!(url);
                if let Some(wait) = arguments.get("wait_ms").and_then(Value::as_u64) {
                    payload["wait_ms"] = json!(wait.min(10_000));
                }
            }
            "snapshot" => {
                let format = arguments
                    .get("format")
                    .and_then(Value::as_str)
                    .unwrap_or("text");
                if !["text", "html"].contains(&format) {
                    return Err("format must be text or html".into());
                }
                payload["format"] = json!(format);
            }
            "click" => {
                let selector = arguments
                    .get("selector")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if selector.is_empty() {
                    return Err("selector is required".into());
                }
                payload["selector"] = json!(selector);
            }
            "type" => {
                let selector = arguments
                    .get("selector")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if selector.is_empty() {
                    return Err("selector is required".into());
                }
                let text = arguments
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or("text is required")?;
                if text.chars().count() > 20_000 {
                    return Err("text is too long".into());
                }
                payload["selector"] = json!(selector);
                payload["text"] = json!(text);
                payload["submit"] = json!(
                    arguments
                        .get("submit")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                );
            }
            "back" | "forward" | "tabs" => {}
            "press" => {
                let key = arguments
                    .get("key")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if key.is_empty() || key.len() > 64 {
                    return Err("key is required (max 64 characters)".into());
                }
                payload["key"] = json!(key);
            }
            "scroll" => {
                let direction = arguments
                    .get("direction")
                    .and_then(Value::as_str)
                    .unwrap_or("down");
                if !["up", "down"].contains(&direction) {
                    return Err("direction must be up or down".into());
                }
                let amount = arguments
                    .get("amount")
                    .and_then(Value::as_u64)
                    .unwrap_or(600)
                    .clamp(1, 20_000);
                payload["direction"] = json!(direction);
                payload["amount"] = json!(amount);
            }
            "console" => {
                let limit = arguments
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(100)
                    .clamp(1, 500);
                payload["limit"] = json!(limit);
            }
            "get_images" => {
                let limit = arguments
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(50)
                    .clamp(1, 100);
                payload["limit"] = json!(limit);
            }
            "screenshot" => {
                payload["full_page"] = json!(
                    arguments
                        .get("full_page")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                );
            }
            "download" => {
                let selector = arguments
                    .get("selector")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if selector.is_empty() {
                    return Err("selector is required".into());
                }
                payload["selector"] = json!(selector);
            }
            "tab_new" => {
                if let Some(url) = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    let parsed =
                        reqwest::Url::parse(url).map_err(|_| "url must be http(s)".to_string())?;
                    ensure_public_url(
                        &parsed,
                        self.context.config.allow_private_urls,
                        &self.context.config.web_blocklist,
                    )
                    .await?;
                    payload["url"] = json!(url);
                }
                if let Some(format) = arguments.get("format").and_then(Value::as_str) {
                    if !["text", "html"].contains(&format) {
                        return Err("format must be text or html".into());
                    }
                    payload["format"] = json!(format);
                }
            }
            "tab_switch" | "tab_close" => {
                let index = arguments
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or("index is required")?;
                if index > 64 {
                    return Err("index is out of range".into());
                }
                payload["index"] = json!(index);
            }
            "close" => {}
            _ => {
                return Err(
                    "action must be open, back, forward, snapshot, click, type, press, scroll, console, get_images, screenshot, download, tabs, tab_new, tab_switch, tab_close or close".into(),
                );
            }
        }
        let result = self.context.executor.browser(payload).await?;
        if action == "screenshot" {
            let encoded = result
                .get("png_base64")
                .and_then(Value::as_str)
                .ok_or("browser returned no screenshot")?;
            let data = STANDARD
                .decode(encoded)
                .map_err(|error| format!("invalid screenshot data: {error}"))?;
            let name = format!("browser-{}.png", uuid::Uuid::new_v4().simple());
            let file = self.store_file(context, &name, "image/png", &data).await?;
            return Ok(json!({
                "file": file,
                "url": result.get("url").cloned().unwrap_or(Value::Null),
                "title": result.get("title").cloned().unwrap_or(Value::Null),
                "width": result.get("width").cloned().unwrap_or(Value::Null),
                "height": result.get("height").cloned().unwrap_or(Value::Null),
            }));
        }
        if action == "download" {
            let encoded = result
                .get("data_base64")
                .and_then(Value::as_str)
                .ok_or("browser returned no download data")?;
            let data = STANDARD
                .decode(encoded)
                .map_err(|error| format!("invalid download data: {error}"))?;
            let raw_name = result
                .get("filename")
                .and_then(Value::as_str)
                .unwrap_or("download.bin");
            let name = std::path::Path::new(raw_name)
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("download.bin")
                .to_string();
            let mime = mime_guess::from_path(&name)
                .first_or_octet_stream()
                .to_string();
            let file = self.store_file(context, &name, &mime, &data).await?;
            return Ok(json!({"file": file, "bytes": data.len()}));
        }
        Ok(result)
    }

    async fn store_file(
        &self,
        context: &ToolCallContext,
        name: &str,
        mime: &str,
        data: &[u8],
    ) -> Result<Value, String> {
        let digest = format!("{:x}", Sha256::digest(data));
        let dir = self.context.config.files_dir_for_user(&context.user_id);
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|error| error.to_string())?;
        let path = dir.join(&digest);
        if !path.exists() {
            tokio::fs::write(&path, data)
                .await
                .map_err(|error| error.to_string())?;
        }
        let file_id = uuid::Uuid::new_v4().simple().to_string();
        let created = crate::db::now_iso();
        sqlx::query(
            "INSERT INTO files(id, user_id, sha256, name, mime, size, path, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&file_id)
        .bind(&context.user_id)
        .bind(&digest)
        .bind(name)
        .bind(mime)
        .bind(data.len() as i64)
        .bind(path.to_string_lossy().to_string())
        .bind(&created)
        .execute(&self.context.db)
        .await
        .map_err(|error| error.to_string())?;
        let url = format!("/v1/files/{file_id}");
        Ok(json!({
            "id": file_id,
            "name": name,
            "mime": mime,
            "size": data.len(),
            "sha256": digest,
            "created_at": created,
            "url": url,
        }))
    }

    async fn shell(&self, arguments: &Value, context: &ToolCallContext) -> Result<Value, String> {
        let command = arguments
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if command.is_empty() {
            return Err("command is required".into());
        }
        let cwd = arguments.get("cwd").and_then(Value::as_str);
        let timeout = arguments
            .get("timeout")
            .and_then(Value::as_u64)
            .unwrap_or(60)
            .clamp(1, 300);
        let result = self
            .context
            .executor
            .exec(&context.executor_scope(), command, cwd, timeout)
            .await?;
        Ok(json!({
            "exit_code": result.get("exit_code"),
            "stdout": result.get("stdout").and_then(Value::as_str).unwrap_or_default().chars().take(20_000).collect::<String>(),
            "stderr": result.get("stderr").and_then(Value::as_str).unwrap_or_default().chars().take(8_000).collect::<String>(),
        }))
    }

    async fn process(&self, arguments: &Value, context: &ToolCallContext) -> Result<Value, String> {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "start" => {
                let command = arguments
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if command.is_empty() {
                    return Err("command is required".into());
                }
                let cwd = arguments.get("cwd").and_then(Value::as_str);
                self.context
                    .executor
                    .process_start(&context.executor_scope(), command, cwd)
                    .await
            }
            "status" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                let mut value = self
                    .context
                    .executor
                    .process_status(&context.executor_scope(), id)
                    .await?;
                truncate_process_output(&mut value);
                Ok(value)
            }
            "wait" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                let timeout = arguments
                    .get("timeout")
                    .and_then(Value::as_u64)
                    .unwrap_or(30)
                    .clamp(1, 300);
                let mut value = self
                    .context
                    .executor
                    .process_wait(&context.executor_scope(), id, timeout)
                    .await?;
                truncate_process_output(&mut value);
                Ok(value)
            }
            "write" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                let data = arguments
                    .get("data")
                    .and_then(Value::as_str)
                    .ok_or("data is required")?;
                if data.len() > 64 * 1024 {
                    return Err("data is too long (max 64KB)".into());
                }
                self.context
                    .executor
                    .process_write(&context.executor_scope(), id, data)
                    .await
            }
            "list" => {
                self.context
                    .executor
                    .process_list(&context.executor_scope())
                    .await
            }
            "kill" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                self.context
                    .executor
                    .process_kill(&context.executor_scope(), id)
                    .await
            }
            other => Err(format!("unknown process action: {other}")),
        }
    }

    async fn read_file(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if path.is_empty() {
            return Err("path is required".into());
        }
        let offset = arguments.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let limit = arguments
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20_000)
            .clamp(1, 100_000) as usize;
        self.context
            .executor
            .read(&context.executor_scope(), path, offset, limit)
            .await
    }

    async fn write_file(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let content = arguments
            .get("content")
            .and_then(Value::as_str)
            .ok_or("path and content are required")?;
        if path.is_empty() {
            return Err("path is required".into());
        }
        if content.len() > 500_000 {
            return Err("content is too large (max 500000 chars)".into());
        }
        self.context
            .executor
            .write(&context.executor_scope(), path, content)
            .await
    }

    async fn patch(&self, arguments: &Value, context: &ToolCallContext) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let old = arguments
            .get("old")
            .and_then(Value::as_str)
            .ok_or("path, old and new are required")?;
        let new = arguments
            .get("new")
            .and_then(Value::as_str)
            .ok_or("path, old and new are required")?;
        if path.is_empty() {
            return Err("path is required".into());
        }
        self.context
            .executor
            .patch(&context.executor_scope(), path, old, new)
            .await
    }

    async fn delete_file(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if path.is_empty() {
            return Err("path is required".into());
        }
        self.context
            .executor
            .delete(&context.executor_scope(), path)
            .await
    }

    async fn move_file(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let from = arguments
            .get("from")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let to = arguments
            .get("to")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if from.is_empty() || to.is_empty() {
            return Err("from and to are required".into());
        }
        self.context
            .executor
            .rename(&context.executor_scope(), from, to)
            .await
    }

    async fn make_dir(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if path.is_empty() {
            return Err("path is required".into());
        }
        self.context
            .executor
            .make_dir(&context.executor_scope(), path)
            .await
    }

    async fn list_dir(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments.get("path").and_then(Value::as_str).unwrap_or(".");
        self.context
            .executor
            .list(&context.executor_scope(), path)
            .await
    }

    async fn send_file(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if path.is_empty() {
            return Err("path is required".into());
        }
        let exported = self
            .context
            .executor
            .export(&context.executor_scope(), path)
            .await?;
        let source = exported
            .get("path")
            .and_then(Value::as_str)
            .ok_or("executor did not return an exported path")?;
        let name = exported
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("artifact.bin")
            .to_string();
        let data = tokio::fs::read(source)
            .await
            .map_err(|error| format!("read exported file: {error}"))?;
        if data.len() > 50 * 1024 * 1024 {
            return Err("file is larger than 50MB".into());
        }
        let digest = format!("{:x}", Sha256::digest(&data));
        let existing: Option<(String,)> =
            sqlx::query_as("SELECT id FROM files WHERE user_id = ? AND sha256 = ? LIMIT 1")
                .bind(&context.user_id)
                .bind(&digest)
                .fetch_optional(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
        let file_id = if let Some((id,)) = existing {
            id
        } else {
            let quota = self.context.config.user_storage_quota_bytes;
            if quota > 0 {
                let used: i64 = sqlx::query_scalar(
                    "SELECT COALESCE(SUM(size), 0) FROM (SELECT DISTINCT sha256, size FROM files WHERE user_id = ?)",
                )
                .bind(&context.user_id)
                .fetch_one(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                if used + data.len() as i64 > quota {
                    return Err(format!(
                        "user storage quota exceeded ({used}/{quota} bytes)"
                    ));
                }
            }
            let files_dir = self.context.config.files_dir_for_user(&context.user_id);
            tokio::fs::create_dir_all(&files_dir)
                .await
                .map_err(|error| error.to_string())?;
            let stored = files_dir.join(&digest);
            if !stored.exists() {
                tokio::fs::write(&stored, &data)
                    .await
                    .map_err(|error| error.to_string())?;
            }
            let mime = mime_guess::from_path(&name)
                .first_or_octet_stream()
                .to_string();
            let text_path = documents::text_path_for(&stored.to_string_lossy());
            let extract_name = name.clone();
            let extract_mime = mime.clone();
            let extract_data = data.clone();
            if let Ok(Some(document)) = tokio::task::spawn_blocking(move || {
                documents::extract(&extract_name, &extract_mime, &extract_data)
            })
            .await
            {
                let _ = tokio::fs::write(&text_path, document.text).await;
            }
            let id = uuid::Uuid::new_v4().simple().to_string();
            sqlx::query(
                "INSERT INTO files(id, user_id, sha256, name, mime, size, path, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(&context.user_id)
            .bind(&digest)
            .bind(&name)
            .bind(&mime)
            .bind(data.len() as i64)
            .bind(stored.to_string_lossy().to_string())
            .bind(now_iso())
            .execute(&self.context.db)
            .await
            .map_err(|error| error.to_string())?;
            id
        };
        let message_seq: Option<i64> = sqlx::query_scalar(
            "SELECT seq FROM messages WHERE turn_id = ? AND role = 'assistant' ORDER BY seq DESC LIMIT 1",
        )
        .bind(&context.turn_id)
        .fetch_optional(&self.context.db)
        .await
        .map_err(|error| error.to_string())?;
        if let Some(seq) = message_seq {
            sqlx::query(
                "INSERT OR IGNORE INTO message_attachments(message_seq, file_id) VALUES(?, ?)",
            )
            .bind(seq)
            .bind(&file_id)
            .execute(&self.context.db)
            .await
            .map_err(|error| error.to_string())?;
        }
        Ok(json!({
            "file_id": file_id,
            "name": name,
            "size": data.len(),
            "attached": message_seq.is_some(),
        }))
    }

    async fn view_image(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let file_id = arguments
            .get("file_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if file_id.is_some() && path.is_some() {
            return Err("provide either path or file_id, not both".into());
        }
        if let Some(file_id) = file_id {
            let row: Option<(String, String, String, i64)> = sqlx::query_as(
                "SELECT name, mime, path, size FROM files WHERE id = ? AND user_id = ?",
            )
            .bind(file_id)
            .bind(&context.user_id)
            .fetch_optional(&self.context.db)
            .await
            .map_err(|error| error.to_string())?;
            let Some((name, mime, stored_path, size)) = row else {
                return Err("file not found".into());
            };
            if !IMAGE_MIMES.contains(&mime.as_str()) {
                return Err(format!("unsupported image type: {mime}"));
            }
            if size > MAX_VIEW_IMAGE_BYTES as i64 {
                return Err("image is larger than 5MB".into());
            }
            let data = tokio::fs::read(&stored_path)
                .await
                .map_err(|error| format!("read image: {error}"))?;
            if data.len() > MAX_VIEW_IMAGE_BYTES {
                return Err("image is larger than 5MB".into());
            }
            return Ok(json!({
                "file_id": file_id,
                "name": name,
                "mime": mime,
                "size": data.len(),
                "note": "The image is attached to this tool result and visible to you."
            }));
        }
        let Some(path) = path else {
            return Err("path or file_id is required".into());
        };
        let image = self
            .context
            .executor
            .read_image(&context.executor_scope(), path)
            .await?;
        let mime = image
            .get("mime")
            .and_then(Value::as_str)
            .ok_or("executor did not return an image mime type")?;
        if !IMAGE_MIMES.contains(&mime) {
            return Err(format!("unsupported image type: {mime}"));
        }
        let encoded = image
            .get("data_base64")
            .and_then(Value::as_str)
            .ok_or("executor did not return image data")?;
        let data = STANDARD
            .decode(encoded)
            .map_err(|error| format!("invalid image data: {error}"))?;
        if data.len() > MAX_VIEW_IMAGE_BYTES {
            return Err("image is larger than 5MB".into());
        }
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("image")
            .to_string();
        let digest = format!("{:x}", Sha256::digest(&data));
        let existing: Option<(String, String, i64)> = sqlx::query_as(
            "SELECT id, name, size FROM files WHERE user_id = ? AND sha256 = ? LIMIT 1",
        )
        .bind(&context.user_id)
        .bind(&digest)
        .fetch_optional(&self.context.db)
        .await
        .map_err(|error| error.to_string())?;
        let (file_id, name, size) = if let Some((id, existing_name, size)) = existing {
            (id, existing_name, size)
        } else {
            let quota = self.context.config.user_storage_quota_bytes;
            if quota > 0 {
                let used: i64 = sqlx::query_scalar(
                    "SELECT COALESCE(SUM(size), 0) FROM (SELECT DISTINCT sha256, size FROM files WHERE user_id = ?)",
                )
                .bind(&context.user_id)
                .fetch_one(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                if used + data.len() as i64 > quota {
                    return Err(format!(
                        "user storage quota exceeded ({used}/{quota} bytes)"
                    ));
                }
            }
            let stored = self.store_file(context, &name, mime, &data).await?;
            let id = stored
                .get("id")
                .and_then(Value::as_str)
                .ok_or("failed to store image")?
                .to_string();
            (id, name, data.len() as i64)
        };
        Ok(json!({
            "file_id": file_id,
            "name": name,
            "mime": mime,
            "size": size,
            "note": "The image is attached to this tool result and visible to you."
        }))
    }

    async fn grep(&self, arguments: &Value, context: &ToolCallContext) -> Result<Value, String> {
        let pattern = arguments
            .get("pattern")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if pattern.is_empty() {
            return Err("pattern is required".into());
        }
        let path = arguments.get("path").and_then(Value::as_str).unwrap_or(".");
        let regex = arguments
            .get("regex")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let glob = arguments.get("glob").and_then(Value::as_str);
        let case_sensitive = arguments
            .get("case_sensitive")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let max_results = arguments
            .get("max_results")
            .and_then(Value::as_u64)
            .unwrap_or(100)
            .clamp(1, 500) as usize;
        self.context
            .executor
            .search(
                &context.executor_scope(),
                pattern,
                path,
                regex,
                glob,
                case_sensitive,
                max_results,
            )
            .await
    }

    async fn glob(&self, arguments: &Value, context: &ToolCallContext) -> Result<Value, String> {
        let pattern = arguments
            .get("pattern")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if pattern.is_empty() {
            return Err("pattern is required".into());
        }
        let path = arguments.get("path").and_then(Value::as_str).unwrap_or(".");
        let max_results = arguments
            .get("max_results")
            .and_then(Value::as_u64)
            .unwrap_or(200)
            .clamp(1, 1_000) as usize;
        self.context
            .executor
            .glob(&context.executor_scope(), pattern, path, max_results)
            .await
    }

    async fn session_search(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let query = arguments
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if query.chars().count() < 2 {
            return Err("query must be at least 2 characters".into());
        }
        let limit = arguments
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(10)
            .clamp(1, 50) as i64;
        let escaped = query
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let rows: Vec<(i64, String, String, String, String, String)> = sqlx::query_as(
            "SELECT m.seq, m.conversation_id, c.title, m.role, m.content, m.created_at \
             FROM messages m JOIN conversations c ON c.id = m.conversation_id \
             WHERE c.user_id = ? AND c.bot_id = ? AND m.draft_content IS NULL \
               AND m.content LIKE ? ESCAPE '\\' \
             ORDER BY m.created_at DESC LIMIT ?",
        )
        .bind(&context.user_id)
        .bind(&context.bot_id)
        .bind(format!("%{escaped}%"))
        .bind(limit)
        .fetch_all(&self.context.db)
        .await
        .map_err(|error| error.to_string())?;
        let hits: Vec<Value> = rows
            .into_iter()
            .map(
                |(seq, conversation_id, conversation_title, role, content, created_at)| {
                    json!({
                        "seq": seq,
                        "conversation_id": conversation_id,
                        "conversation_title": conversation_title,
                        "role": role,
                        "snippet": search_snippet(&content, query),
                        "created_at": created_at,
                    })
                },
            )
            .collect();
        Ok(json!({"query": query, "hits": hits}))
    }

    async fn web_search(&self, arguments: &Value) -> Result<Value, String> {
        let query = arguments
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if query.is_empty() {
            return Err("query is required".into());
        }
        let base = self
            .context
            .config
            .searxng_url
            .as_ref()
            .ok_or("web_search is not configured; set SEARXNG_URL")?;
        let count = arguments
            .get("count")
            .and_then(Value::as_u64)
            .unwrap_or(5)
            .clamp(1, 10) as usize;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|error| error.to_string())?;
        let response = client
            .get(format!("{}/search", base.trim_end_matches('/')))
            .query(&[("q", query), ("format", "json")])
            .send()
            .await
            .map_err(|error| format!("web_search failed: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("web_search returned {}", response.status()));
        }
        let data: Value = response
            .json()
            .await
            .map_err(|error| format!("web_search returned invalid JSON: {error}"))?;
        let results: Vec<Value> = data
            .get("results")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .take(count)
                    .map(|item| {
                        json!({
                            "title": item.get("title").and_then(Value::as_str).unwrap_or_default(),
                            "url": item.get("url").and_then(Value::as_str).unwrap_or_default(),
                            "snippet": item.get("content").and_then(Value::as_str).unwrap_or_default().chars().take(500).collect::<String>(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({"query": query, "results": results}))
    }

    async fn web_extract(&self, arguments: &Value) -> Result<Value, String> {
        let raw = arguments
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let mut url = reqwest::Url::parse(raw).map_err(|_| "url must be http(s)".to_string())?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("personal-agent/0.1")
            .build()
            .map_err(|error| error.to_string())?;

        let mut response = None;
        for _ in 0..4 {
            ensure_public_url(
                &url,
                self.context.config.allow_private_urls,
                &self.context.config.web_blocklist,
            )
            .await?;
            let current = client
                .get(url.clone())
                .send()
                .await
                .map_err(|error| format!("web_extract failed: {error}"))?;
            if current.status().is_redirection() {
                let location = current
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or("redirect without location")?;
                url = url.join(location).map_err(|error| error.to_string())?;
                response = Some(current);
                continue;
            }
            response = Some(current);
            break;
        }
        let response = response.ok_or("web_extract failed: no response")?;
        if !response.status().is_success() {
            return Err(format!("web_extract returned {}", response.status()));
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string();
        if !content_type.contains("text/html") && !content_type.contains("text/plain") {
            return Err(format!("unsupported content type: {content_type}"));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|error| format!("web_extract failed: {error}"))?;
        if bytes.len() > 2_000_000 {
            return Err("page is larger than 2MB".into());
        }
        let body = String::from_utf8_lossy(&bytes);
        if content_type.contains("text/plain") {
            return Ok(
                json!({"url": url.to_string(), "title": "", "text": body.chars().take(20_000).collect::<String>()}),
            );
        }
        let script = Regex::new(
            r"(?is)<script[^>]*>.*?</script>|<style[^>]*>.*?</style>|<noscript[^>]*>.*?</noscript>|<svg[^>]*>.*?</svg>",
        )
        .unwrap();
        let tags = Regex::new(r"(?s)<[^>]+>").unwrap();
        let text = script.replace_all(&body, " ");
        let text = tags.replace_all(&text, " ");
        let text = html_escape::decode_html_entities(&text);
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(json!({
            "url": url.to_string(),
            "title": html_title(&body),
            "text": text.chars().take(20_000).collect::<String>(),
        }))
    }

    async fn skills_list(&self, context: &ToolCallContext) -> Result<Value, String> {
        let skills =
            SkillStore::new(self.context.config.skills_dir_for_user(&context.user_id)).list();
        Ok(json!({
            "skills": skills.iter().map(|skill| json!({
                "name": skill.name,
                "description": skill.description,
            })).collect::<Vec<_>>()
        }))
    }

    async fn skill_view(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let skills = SkillStore::new(self.context.config.skills_dir_for_user(&context.user_id));
        let name = arguments
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let skill = skills
            .get(name)
            .ok_or_else(|| format!("skill not found: {name}"))?;
        if let Err(error) =
            crate::services::skills::record_usage(&self.context.db, &context.user_id, &skill.name)
                .await
        {
            tracing::warn!(%error, "failed to record skill usage");
        }
        if let Some(path) = arguments
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let content = skills.read_file(name, path)?;
            return Ok(json!({
                "name": skill.name,
                "path": path,
                "content": content,
            }));
        }
        Ok(json!({
            "name": skill.name,
            "description": skill.description,
            "content": skill.content,
        }))
    }

    async fn skill_manage(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let skills = SkillStore::new(self.context.config.skills_dir_for_user(&context.user_id));
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let name = arguments
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "create" | "update" => {
                let description = arguments
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let pinned = arguments.get("pinned").and_then(Value::as_bool);
                let skill = skills.upsert(name, description, content, pinned)?;
                Ok(json!({"name": skill.name, "description": skill.description}))
            }
            "delete" => {
                let deleted = skills.delete(name)?;
                Ok(json!({"deleted": deleted}))
            }
            "write_file" => {
                let path = arguments
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or("path is required for write_file")?;
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or("content is required for write_file")?;
                skills.write_file(name, path, content)?;
                Ok(json!({"name": name, "path": path, "written": content.len()}))
            }
            "delete_file" => {
                let path = arguments
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or("path is required for delete_file")?;
                skills.delete_file(name, path)?;
                Ok(json!({"name": name, "path": path, "deleted": true}))
            }
            _ => Err("action must be create, update, delete, write_file or delete_file".into()),
        }
    }

    async fn cronjob(&self, arguments: &Value, context: &ToolCallContext) -> Result<Value, String> {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "create" => {
                let schedule = arguments
                    .get("schedule")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("schedule is required for create")?;
                let prompt = arguments
                    .get("prompt")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("prompt is required for create")?;
                let timezone = arguments
                    .get("timezone")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .unwrap_or("UTC");
                let name = arguments
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        prompt
                            .lines()
                            .next()
                            .unwrap_or("Scheduled task")
                            .chars()
                            .take(80)
                            .collect()
                    });
                let skills = self.cron_skills(arguments, context)?;
                let enabled = arguments
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let max_retries = arguments
                    .get("max_retries")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let retry_backoff_seconds = arguments
                    .get("retry_backoff_seconds")
                    .and_then(Value::as_i64)
                    .unwrap_or(60);
                let catch_up_max = arguments
                    .get("catch_up_max")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let row = jobs::create_job(
                    &self.context.db,
                    &context.user_id,
                    &context.bot_id,
                    &name,
                    schedule,
                    prompt,
                    None,
                    timezone,
                    None,
                    &skills,
                    enabled,
                    max_retries,
                    retry_backoff_seconds,
                    catch_up_max,
                )
                .await
                .map_err(|error| error.to_string())?;
                self.audit_job(
                    context,
                    "job.created",
                    &row.id,
                    json!({
                        "name": row.name,
                        "schedule": row.schedule,
                    }),
                )
                .await;
                Ok(jobs::serialize_job(&row))
            }
            "list" => {
                let rows = jobs::list_jobs(&self.context.db, &context.user_id)
                    .await
                    .map_err(|error| error.to_string())?;
                let items: Vec<Value> = rows
                    .iter()
                    .filter(|row| row.bot_id == context.bot_id)
                    .map(jobs::serialize_job)
                    .collect();
                Ok(json!({"jobs": items}))
            }
            "get" => {
                let job = self.scoped_job(arguments, context).await?;
                Ok(jobs::serialize_job(&job))
            }
            "runs" => {
                let job = self.scoped_job(arguments, context).await?;
                let runs = jobs::list_runs(&self.context.db, &job.id, 20)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(json!({"job_id": job.id, "runs": runs}))
            }
            "update" => {
                let job = self.scoped_job(arguments, context).await?;
                let skills = if arguments.get("skills").is_some() {
                    Some(self.cron_skills(arguments, context)?)
                } else {
                    None
                };
                let changes = JobChanges {
                    name: arguments
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    schedule: arguments
                        .get("schedule")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    prompt: arguments
                        .get("prompt")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    command: None,
                    timezone: arguments
                        .get("timezone")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    conversation_id: None,
                    skills,
                    enabled: arguments.get("enabled").and_then(Value::as_bool),
                    max_retries: arguments.get("max_retries").and_then(Value::as_i64),
                    retry_backoff_seconds: arguments
                        .get("retry_backoff_seconds")
                        .and_then(Value::as_i64),
                    catch_up_max: arguments.get("catch_up_max").and_then(Value::as_i64),
                };
                let job = jobs::update_job(&self.context.db, &job.id, changes)
                    .await
                    .map_err(|error| error.to_string())?
                    .ok_or("job not found")?;
                self.audit_job(
                    context,
                    "job.updated",
                    &job.id,
                    json!({
                        "enabled": job.enabled != 0,
                    }),
                )
                .await;
                Ok(jobs::serialize_job(&job))
            }
            "pause" | "resume" => {
                let job = self.scoped_job(arguments, context).await?;
                let enabled = action == "resume";
                let job = jobs::update_job(
                    &self.context.db,
                    &job.id,
                    JobChanges {
                        name: None,
                        schedule: None,
                        prompt: None,
                        command: None,
                        timezone: None,
                        conversation_id: None,
                        skills: None,
                        enabled: Some(enabled),
                        max_retries: None,
                        retry_backoff_seconds: None,
                        catch_up_max: None,
                    },
                )
                .await
                .map_err(|error| error.to_string())?
                .ok_or("job not found")?;
                let verb = if enabled { "job.resumed" } else { "job.paused" };
                self.audit_job(context, verb, &job.id, json!({})).await;
                Ok(jobs::serialize_job(&job))
            }
            "run" => {
                let job = self.scoped_job(arguments, context).await?;
                let scheduler = self
                    .scheduler
                    .get()
                    .ok_or("scheduler is not ready")?
                    .clone();
                self.audit_job(
                    context,
                    "job.triggered",
                    &job.id,
                    json!({
                        "trigger": "manual",
                    }),
                )
                .await;
                // Run inline (rather than tokio::spawn) so the tool future
                // stays non-Send like the rest of the recursive turn loop.
                let run = scheduler
                    .run_job(&job.id, "manual")
                    .await
                    .map_err(|error| error.to_string())?;
                let status = run
                    .as_ref()
                    .and_then(|value| value.get("status"))
                    .and_then(Value::as_str)
                    .unwrap_or("triggered");
                Ok(json!({"status": status, "run": run}))
            }
            "remove" => {
                let job = self.scoped_job(arguments, context).await?;
                jobs::delete_job(&self.context.db, &job.id)
                    .await
                    .map_err(|error| error.to_string())?;
                self.audit_job(context, "job.deleted", &job.id, json!({}))
                    .await;
                Ok(json!({"deleted": true}))
            }
            _ => Err(
                "action must be create, list, get, update, pause, resume, run, runs or remove"
                    .into(),
            ),
        }
    }

    fn cron_skills(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Vec<String>, String> {
        let skills: Vec<String> = match arguments.get("skills") {
            None => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .collect(),
            Some(_) => return Err("skills must be an array of skill names".into()),
        };
        let store = SkillStore::new(self.context.config.skills_dir_for_user(&context.user_id));
        for skill in &skills {
            if store.get(skill).is_none() {
                return Err(format!("skill not found: {skill}"));
            }
        }
        Ok(skills)
    }

    async fn scoped_job(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<jobs::JobRow, String> {
        let job_id = arguments
            .get("job_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or("job_id is required")?;
        jobs::get_job(&self.context.db, job_id)
            .await
            .map_err(|error| error.to_string())?
            .filter(|row| row.user_id == context.user_id && row.bot_id == context.bot_id)
            .ok_or_else(|| "job not found".to_string())
    }

    async fn audit_job(
        &self,
        context: &ToolCallContext,
        action: &str,
        job_id: &str,
        detail: Value,
    ) {
        let _ = audit::record_scoped(
            &self.context.db,
            None,
            Some(&context.user_id),
            Some(&context.bot_id),
            action,
            Some(job_id),
            detail,
        )
        .await;
    }

    async fn subagent(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let goal = arguments
            .get("goal")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let runtime = self
            .runtime
            .get()
            .ok_or("subagent runtime is not ready")?
            .clone();
        let background = arguments
            .get("background")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(tasks) = arguments.get("tasks") {
            if !goal.is_empty() {
                return Err("pass either goal or tasks, not both".into());
            }
            let tasks = tasks.as_array().ok_or("tasks must be an array")?;
            let tasks: Vec<subagents::SubagentTask> = tasks
                .iter()
                .map(|task| {
                    Ok(subagents::SubagentTask {
                        goal: task
                            .get("goal")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        context: task
                            .get("context")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        output_schema: task.get("output_schema").cloned(),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let results = subagents::run_tasks(
                &runtime,
                &self.context.db,
                &tasks,
                Some(&context.conversation_id),
                Some(&context.turn_id),
                &context.user_id,
                &context.bot_id,
                background,
            )
            .await
            .map_err(|error| error.to_string())?;
            let results: Vec<Value> = results
                .into_iter()
                .enumerate()
                .map(|(index, result)| match result {
                    Ok(result) => result.to_json(),
                    Err(error) => json!({
                        "index": index,
                        "status": "failed",
                        "error": error.to_string(),
                    }),
                })
                .collect();
            return Ok(json!({"results": results}));
        }
        let output_schema = arguments.get("output_schema");
        let result = if background {
            subagents::start_background_subagent(
                &runtime,
                &self.context.db,
                goal,
                Some(&context.conversation_id),
                Some(&context.turn_id),
                &context.user_id,
                &context.bot_id,
                output_schema,
            )
            .await
        } else {
            subagents::run_subagent(
                &runtime,
                &self.context.db,
                goal,
                Some(&context.conversation_id),
                Some(&context.turn_id),
                &context.user_id,
                &context.bot_id,
                output_schema,
            )
            .await
        }
        .map_err(|error| error.to_string())?;
        Ok(result.to_json())
    }

    async fn subagent_status(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let run_id = arguments
            .get("run_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        subagents::run_status(&self.context.db, &context.user_id, &context.bot_id, run_id)
            .await
            .map_err(|error| error.to_string())
    }

    async fn todo(&self, arguments: &Value, context: &ToolCallContext) -> Result<Value, String> {
        let conversation_id = context.conversation_id.trim();
        if conversation_id.is_empty() {
            return Err("todo requires an active conversation".into());
        }
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "add" => {
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("content is required")?;
                if content.chars().count() > 500 {
                    return Err("todo content is too long (max 500 chars)".into());
                }
                let count: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM todos WHERE conversation_id = ? AND status != 'completed'",
                )
                .bind(conversation_id)
                .fetch_one(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                if count >= 100 {
                    return Err("too many open todos (max 100); complete or remove some".into());
                }
                let id = uuid::Uuid::new_v4().simple().to_string();
                let now = now_iso();
                sqlx::query(
                    "INSERT INTO todos(id, conversation_id, user_id, bot_id, content, status, created_at, updated_at) VALUES(?, ?, ?, ?, ?, 'pending', ?, ?)",
                )
                .bind(&id)
                .bind(conversation_id)
                .bind(&context.user_id)
                .bind(&context.bot_id)
                .bind(content)
                .bind(&now)
                .bind(&now)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                Ok(json!({"todo": {"id": id, "content": content, "status": "pending"}}))
            }
            "list" => {
                let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
                    "SELECT id, content, status, created_at, updated_at FROM todos WHERE conversation_id = ? ORDER BY CASE status WHEN 'in_progress' THEN 0 WHEN 'pending' THEN 1 ELSE 2 END, created_at",
                )
                .bind(conversation_id)
                .fetch_all(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let todos: Vec<Value> = rows
                    .into_iter()
                    .map(|(id, content, status, created_at, updated_at)| {
                        json!({
                            "id": id,
                            "content": content,
                            "status": status,
                            "created_at": created_at,
                            "updated_at": updated_at,
                        })
                    })
                    .collect();
                Ok(json!({"todos": todos}))
            }
            "update" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                let status = arguments
                    .get("status")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                if content.is_none() && status.is_none() {
                    return Err("content or status is required".into());
                }
                if let Some(status) = status {
                    if !["pending", "in_progress", "completed"].contains(&status) {
                        return Err("status must be pending, in_progress or completed".into());
                    }
                }
                let existing: Option<(String, String)> = sqlx::query_as(
                    "SELECT content, status FROM todos WHERE id = ? AND conversation_id = ?",
                )
                .bind(id)
                .bind(conversation_id)
                .fetch_optional(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let Some((old_content, old_status)) = existing else {
                    return Err("todo not found".into());
                };
                let content = content.unwrap_or(&old_content);
                let status = status.unwrap_or(&old_status);
                sqlx::query(
                    "UPDATE todos SET content = ?, status = ?, updated_at = ? WHERE id = ? AND conversation_id = ?",
                )
                .bind(content)
                .bind(status)
                .bind(now_iso())
                .bind(id)
                .bind(conversation_id)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                Ok(json!({"todo": {"id": id, "content": content, "status": status}}))
            }
            "remove" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                let result = sqlx::query("DELETE FROM todos WHERE id = ? AND conversation_id = ?")
                    .bind(id)
                    .bind(conversation_id)
                    .execute(&self.context.db)
                    .await
                    .map_err(|error| error.to_string())?;
                if result.rows_affected() == 0 {
                    return Err("todo not found".into());
                }
                Ok(json!({"removed": id}))
            }
            "clear" => {
                let result = sqlx::query("DELETE FROM todos WHERE conversation_id = ?")
                    .bind(conversation_id)
                    .execute(&self.context.db)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(json!({"removed": result.rows_affected()}))
            }
            other => Err(format!("unknown todo action: {other}")),
        }
    }

    async fn goal(&self, arguments: &Value, context: &ToolCallContext) -> Result<Value, String> {
        let conversation_id = context.conversation_id.trim();
        if conversation_id.is_empty() {
            return Err("goal requires an active conversation".into());
        }
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "create" => {
                let objective = arguments
                    .get("objective")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("objective is required")?;
                if objective.chars().count() > 4_000 {
                    return Err("objective is too long (max 4000 chars)".into());
                }
                if injection::looks_suspicious(objective) {
                    return Err("goal objective contains injection-like instructions".into());
                }
                let open: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM goals WHERE conversation_id = ? AND status IN ('active', 'paused')",
                )
                .bind(conversation_id)
                .fetch_one(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                if open >= 20 {
                    return Err("too many active goals (max 20); complete or remove some".into());
                }
                let id = uuid::Uuid::new_v4().simple().to_string();
                let now = now_iso();
                sqlx::query(
                    "INSERT INTO goals(id, user_id, bot_id, conversation_id, objective, status, created_at, updated_at) VALUES(?, ?, ?, ?, ?, 'active', ?, ?)",
                )
                .bind(&id)
                .bind(&context.user_id)
                .bind(&context.bot_id)
                .bind(conversation_id)
                .bind(objective)
                .bind(&now)
                .bind(&now)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let _ = audit::record_scoped(
                    &self.context.db,
                    None,
                    Some(&context.user_id),
                    Some(&context.bot_id),
                    "goal.created",
                    Some(&id),
                    json!({"conversation_id": conversation_id}),
                )
                .await;
                Ok(json!({"goal": {
                    "id": id,
                    "objective": objective,
                    "status": "active",
                    "conversation_id": conversation_id,
                }}))
            }
            "list" => {
                let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
                    "SELECT id, objective, status, created_at, updated_at FROM goals WHERE conversation_id = ? AND user_id = ? ORDER BY created_at ASC",
                )
                .bind(conversation_id)
                .bind(&context.user_id)
                .fetch_all(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                Ok(json!({
                    "goals": rows
                        .into_iter()
                        .map(|(id, objective, status, created_at, updated_at)| json!({
                            "id": id,
                            "objective": objective,
                            "status": status,
                            "created_at": created_at,
                            "updated_at": updated_at,
                        }))
                        .collect::<Vec<_>>()
                }))
            }
            "update" => {
                let id = arguments
                    .get("goal_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("goal_id is required")?;
                let objective = arguments
                    .get("objective")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                let status = arguments
                    .get("status")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                if objective.is_none() && status.is_none() {
                    return Err("objective or status is required".into());
                }
                if objective.is_some_and(|value| value.chars().count() > 4_000) {
                    return Err("objective is too long (max 4000 chars)".into());
                }
                if objective.is_some_and(injection::looks_suspicious) {
                    return Err("goal objective contains injection-like instructions".into());
                }
                if let Some(status) = status {
                    if !["active", "paused", "completed", "cancelled"].contains(&status) {
                        return Err("status must be active, paused, completed or cancelled".into());
                    }
                }
                let existing: Option<(String, String)> = sqlx::query_as(
                    "SELECT objective, status FROM goals WHERE id = ? AND conversation_id = ? AND user_id = ?",
                )
                .bind(id)
                .bind(conversation_id)
                .bind(&context.user_id)
                .fetch_optional(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let Some((old_objective, old_status)) = existing else {
                    return Err("goal not found".into());
                };
                let objective = objective.unwrap_or(&old_objective);
                let status = status.unwrap_or(&old_status);
                sqlx::query(
                    "UPDATE goals SET objective = ?, status = ?, updated_at = ? WHERE id = ? AND conversation_id = ? AND user_id = ?",
                )
                .bind(objective)
                .bind(status)
                .bind(now_iso())
                .bind(id)
                .bind(conversation_id)
                .bind(&context.user_id)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let _ = audit::record_scoped(
                    &self.context.db,
                    None,
                    Some(&context.user_id),
                    Some(&context.bot_id),
                    "goal.updated",
                    Some(id),
                    json!({"status": status}),
                )
                .await;
                Ok(json!({"goal": {
                    "id": id,
                    "objective": objective,
                    "status": status,
                    "conversation_id": conversation_id,
                }}))
            }
            "remove" => {
                let id = arguments
                    .get("goal_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("goal_id is required")?;
                let result = sqlx::query(
                    "DELETE FROM goals WHERE id = ? AND conversation_id = ? AND user_id = ?",
                )
                .bind(id)
                .bind(conversation_id)
                .bind(&context.user_id)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                if result.rows_affected() == 0 {
                    return Err("goal not found".into());
                }
                let _ = audit::record_scoped(
                    &self.context.db,
                    None,
                    Some(&context.user_id),
                    Some(&context.bot_id),
                    "goal.deleted",
                    Some(id),
                    json!({"conversation_id": conversation_id}),
                )
                .await;
                Ok(json!({"removed": id}))
            }
            other => Err(format!("unknown goal action: {other}")),
        }
    }

    async fn memory(&self, arguments: &Value, context: &ToolCallContext) -> Result<Value, String> {
        let memories = MemoryService::new(self.context.db.clone(), self.context.config.clone());
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "add" => {
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let added = memories
                    .add(
                        &context.user_id,
                        &context.bot_id,
                        content,
                        "manual",
                        Some(&context.conversation_id),
                    )
                    .await?;
                Ok(json!({
                    "added": added.get("content").cloned().unwrap_or_else(|| json!(content.trim())),
                    "memory": added
                }))
            }
            "list" => Ok(json!({
                "entries": memories
                    .list(&context.user_id, &context.bot_id, 100)
                    .await?
                    .into_iter()
                    .map(|row| row.content)
                    .collect::<Vec<_>>(),
            })),
            "patch" => {
                let substring = arguments
                    .get("substring")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                match memories
                    .patch(&context.user_id, &context.bot_id, substring, content)
                    .await?
                {
                    Some(memory) => Ok(json!({"patched": true, "memory": memory})),
                    None => Err(format!("no memory matched: {substring}")),
                }
            }
            "remove" => {
                let substring = arguments
                    .get("substring")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let removed = memories
                    .remove(&context.user_id, &context.bot_id, substring)
                    .await?;
                Ok(json!({"removed": removed}))
            }
            _ => Err("action must be add, list, patch or remove".into()),
        }
    }
}

fn search_terms(query: &str) -> Vec<String> {
    query
        .to_ascii_lowercase()
        .split(|character: char| {
            !character.is_alphanumeric() && character != '_' && character != '-' && character != ':'
        })
        .filter(|term| !term.is_empty())
        .map(str::to_string)
        .collect()
}

/// Every term must match at least one searchable field. Names outweigh
/// descriptions so `mail` prefers `send_mail` over an unrelated server whose
/// description happens to mention mail.
fn tool_search_score(tool: &McpTool, terms: &[String]) -> i64 {
    if terms.is_empty() {
        return 1;
    }
    let name = tool.exposed_name.to_ascii_lowercase();
    let description = tool.description.to_ascii_lowercase();
    let server = tool.server_name.to_ascii_lowercase();
    let mut score = 0;
    for term in terms {
        let term_score = if name == *term {
            100
        } else if name.contains(term) {
            40
        } else if description.contains(term) {
            10
        } else if server.contains(term) {
            5
        } else {
            return 0;
        };
        score += term_score;
    }
    score
}

pub(crate) fn host_blocked(host: &str, blocklist: &[String]) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    blocklist.iter().any(|entry| {
        let entry = entry
            .trim()
            .trim_start_matches('.')
            .trim_end_matches('.')
            .to_ascii_lowercase();
        !entry.is_empty() && (host == entry || host.ends_with(&format!(".{entry}")))
    })
}

pub(crate) async fn ensure_public_url(
    url: &reqwest::Url,
    allow_private: bool,
    blocklist: &[String],
) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("url must be http(s)".into());
    }
    let host = url.host_str().ok_or("url has no host")?;
    // `host_str` keeps the brackets around IPv6 literals.
    let host = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    if host_blocked(host, blocklist) {
        return Err("host is blocked by WEB_BLOCKLIST".into());
    }
    if allow_private {
        return Ok(());
    }
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") || lower == "metadata.google.internal"
    {
        return Err("private, loopback and link-local hosts are blocked".into());
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if is_private_ip(ip) {
            return Err("private, loopback and link-local hosts are blocked".into());
        }
        return Ok(());
    }
    let addrs = tokio::net::lookup_host((host, 0))
        .await
        .map_err(|_| "hostname could not be resolved".to_string())?;
    for addr in addrs {
        if is_private_ip(addr.ip()) {
            return Err("private, loopback and link-local hosts are blocked".into());
        }
    }
    Ok(())
}

fn html_title(html: &str) -> String {
    static TITLE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(?is)<title[^>]*>(.*?)</title>").expect("valid title regex")
    });
    let Some(capture) = TITLE.captures(html) else {
        return String::new();
    };
    let text = capture
        .get(1)
        .map(|value| value.as_str())
        .unwrap_or_default();
    let text = tags_pattern().replace_all(text, " ");
    let text = html_escape::decode_html_entities(&text);
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(300)
        .collect()
}

fn tags_pattern() -> &'static Regex {
    static TAGS: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"(?s)<[^>]+>").expect("valid tag regex"));
    &TAGS
}

fn search_snippet(content: &str, query: &str) -> String {
    let lower = content.to_lowercase();
    let needle = query.to_lowercase();
    let mut start = lower.find(&needle).unwrap_or(0).saturating_sub(80);
    while start > 0 && !content.is_char_boundary(start) {
        start -= 1;
    }
    content
        .chars()
        .skip(content[..start].chars().count())
        .take(300)
        .collect()
}

pub(crate) fn is_private_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let octets = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                // Carrier-grade NAT, including some cloud metadata services.
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        }
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_private_ip(std::net::IpAddr::V4(v4)))
        }
    }
}

fn truncate_process_output(value: &mut Value) {
    for (key, limit) in [("stdout", 20_000usize), ("stderr", 8_000)] {
        if let Some(text) = value.get(key).and_then(Value::as_str) {
            let total = text.chars().count();
            if total > limit {
                value[key] = Value::String(text.chars().skip(total - limit).collect());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ssrf_guard_blocks_private_targets_unless_allowed() {
        for raw in [
            "http://127.0.0.1/",
            "http://10.1.2.3/",
            "http://169.254.169.254/latest/meta-data",
            "http://localhost/",
            "http://metadata.google.internal/",
            "http://100.100.100.200/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
        ] {
            let url = reqwest::Url::parse(raw).unwrap();
            assert!(
                ensure_public_url(&url, false, &[]).await.is_err(),
                "should block {raw}"
            );
        }
        let local = reqwest::Url::parse("http://127.0.0.1:8080/").unwrap();
        assert!(ensure_public_url(&local, true, &[]).await.is_ok());
        let ftp = reqwest::Url::parse("ftp://example.com/").unwrap();
        assert!(ensure_public_url(&ftp, true, &[]).await.is_err());

        let blocked = vec!["example.com".to_string()];
        for raw in ["https://example.com/", "https://docs.example.com/x"] {
            let url = reqwest::Url::parse(raw).unwrap();
            assert!(ensure_public_url(&url, true, &blocked).await.is_err());
        }
        let lookalike = reqwest::Url::parse("https://notexample.com/").unwrap();
        assert!(!host_blocked("notexample.com", &blocked));
        assert!(!host_blocked(lookalike.host_str().unwrap(), &blocked));
    }

    #[test]
    fn extracts_html_title_and_decodes_entities() {
        assert_eq!(
            html_title("<html><head><title> Hello &amp;  World </title></head></html>"),
            "Hello & World"
        );
        assert_eq!(html_title("<html><body>no title</body></html>"), "");
    }
}
