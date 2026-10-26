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
use crate::services::browser_credentials;
use crate::services::documents;
use crate::services::hooks;
use crate::services::injection;
use crate::services::jobs::{self, JobChanges};
use crate::services::mcp::{McpHub, McpTool};
use crate::services::memories::MemoryService;
use crate::services::memory::MemoryStore;
use crate::services::plugins;
use crate::services::scheduler::Scheduler;
use crate::services::secrets::SecretStore;
use crate::services::skills::SkillStore;
use crate::services::subagents;

use super::executor_client::ExecutorClient;
use super::keys::{ApiKeyRing, should_rotate_key};
use super::providers::ProviderRouter;
use super::runtime::AgentRuntime;
use super::types::{ImageInput, Message, ProviderEvent, ToolCall};
use tokio::sync::OnceCell;
use tokio::sync::mpsc;

const IMAGE_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
const MAX_VIEW_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const MAX_EXEC_CODE_CHARS: usize = 50_000;
const MAX_CDP_PARAMS_CHARS: usize = 100_000;
const MAX_EXECUTE_CODE_CHARS: usize = 100_000;
const MAX_EXECUTE_CODE_TOOL_CALLS: usize = 50;
const MAX_EXECUTE_CODE_TOOL_ARGS_CHARS: usize = 200_000;
const MAX_EXECUTE_CODE_STDOUT_CHARS: usize = 50_000;
const MAX_EXECUTE_CODE_STDERR_CHARS: usize = 10_000;

/// Tools a script may call. Shell is included for parity with the terminal
/// tool, but stays foreground-only, is screened by the same hardline and
/// deny-list policy, and passes through `pre_command` hooks. Interactive or
/// externally visible tools (process, browser, MCP, subagent) are excluded so
/// code cannot start side effects that outlive the approved execution.
const EXECUTE_CODE_TOOLS: &[&str] = &[
    "shell",
    "read_file",
    "write_file",
    "patch",
    "list_dir",
    "grep",
    "glob",
    "web_search",
    "web_extract",
    "session_search",
    "view_image",
];

/// Raw CDP methods exposed by the browser tool. Fetch/network interception,
/// cookie/storage access, navigation and target management are deliberately
/// absent: they would bypass the SSRF guard or expose credentials.
const BROWSER_CDP_METHODS: &[&str] = &[
    "Runtime.evaluate",
    "Runtime.getProperties",
    "Runtime.compileScript",
    "DOM.getDocument",
    "DOM.querySelector",
    "DOM.querySelectorAll",
    "DOM.getOuterHTML",
    "DOM.describeNode",
    "DOM.getBoxModel",
    "Page.captureScreenshot",
    "Page.getLayoutMetrics",
    "Page.getNavigationHistory",
    "Page.getFrameTree",
    "Emulation.setDeviceMetricsOverride",
    "Emulation.clearDeviceMetricsOverride",
    "Emulation.setEmulatedMedia",
    "Input.dispatchMouseEvent",
    "Input.dispatchKeyEvent",
    "Input.insertText",
    "Log.enable",
    "Log.clear",
    "Performance.getMetrics",
    "Performance.enable",
    "Accessibility.getFullAXTree",
    "CSS.getComputedStyleForNode",
];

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
                    "name": "execute_code",
                    "description": "Run a Python 3 script that can call tools programmatically. Use it for workflows with three or more tool calls, filtering large results, loops or conditional branching. Only what the script prints is returned to the model. Import tools with `from wency_tools import read_file, write_file, ...`, or call `wency_tools.call_tool(name, arguments)`. Available: read_file, write_file, patch, list_dir, grep, glob, web_search, web_extract, session_search, view_image, shell (foreground). Limits: 300s, 50 tool calls, 50KB stdout, 10KB stderr.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "code": {"type": "string", "description": "Python 3 source. Write results with print()."},
                            "timeout_seconds": {"type": "integer", "description": "Seconds before execution is killed (1-300, default 60)."}
                        },
                        "required": ["code"],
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
                    "name": "vision_analyze",
                    "description": "Analyze an image with a vision-capable model and return text. Use for detailed inspection, OCR, charts or screenshots when a textual answer is enough. Accepts a workspace path, an uploaded/generated file_id, or a public image URL.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string", "description": "Image path relative to the workspace."},
                            "file_id": {"type": "string", "description": "Uploaded or generated file id."},
                            "image_url": {"type": "string", "description": "Public http(s) image URL."},
                            "prompt": {"type": "string", "description": "Question or instruction for the vision model."},
                            "detail": {"type": "string", "enum": ["low", "high", "auto"], "description": "Optional detail hint."}
                        },
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "image_generate",
                    "description": "Generate an image from a text prompt, or edit/transform an existing image with image_url. Uses the configured OpenAI-compatible image model. Returns a stored file with a file id and URL.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "prompt": {"type": "string"},
                            "size": {"type": "string", "description": "Optional size such as 1024x1024, 1536x1024 or auto."},
                            "image_url": {"type": "string", "description": "Public image URL to edit instead of generating from scratch."},
                            "reference_image_urls": {"type": "array", "items": {"type": "string"}, "maxItems": 4, "description": "Optional reference images for style or subject guidance."}
                        },
                        "required": ["prompt"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "video_analyze",
                    "description": "Analyze a video from the workspace or a public URL. Extracts metadata and sampled frames with ffmpeg, then describes each frame with a vision model. Requires ffmpeg on the executor host.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string", "description": "Video path relative to the workspace."},
                            "url": {"type": "string", "description": "Public http(s) video URL."},
                            "prompt": {"type": "string", "description": "What to look for in the video."},
                            "max_frames": {"type": "integer", "description": "Frames to sample, 1-8 (default 6)."}
                        },
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "video_generate",
                    "description": "Generate a video from a text prompt, animate a still image with image_url, or edit/extend an existing video with video_url (xAI). Uses the configured server-side video provider. Returns a stored video file.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "prompt": {"type": "string"},
                            "operation": {"type": "string", "enum": ["generate", "edit", "extend"], "description": "Defaults to generate. edit and extend require the xAI provider."},
                            "image_url": {"type": "string", "description": "Optional public image URL to animate."},
                            "video_url": {"type": "string", "description": "Public video URL to edit or extend (xAI only)."}
                        },
                        "required": ["prompt"],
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
                    "name": "manage_connections",
                    "description": "Inspect or enable MCP connections for this user. Actions: status lists configured MCP servers without secrets; enable turns a disabled server on and refreshes its tools. Hosted connectors are not available in API mode.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["status", "enable"]},
                            "name": {"type": "string", "description": "Server name or id for enable."},
                            "mcp": {"type": "boolean", "description": "Must be true for MCP targets."}
                        },
                        "required": ["action"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "manage_catalog",
                    "description": "Search the local plugin and skill catalog. The API backend has no hosted plugin catalog, so install returns instructions for adding a manifest or creating a skill instead.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["search", "install"]},
                            "query": {"type": "string", "description": "Search text."},
                            "kind": {"type": "string", "enum": ["all", "plugin", "skill"], "description": "Filter for search."},
                            "items": {
                                "type": "array",
                                "maxItems": 10,
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "kind": {"type": "string"},
                                        "id": {"type": "string"}
                                    },
                                    "required": ["kind", "id"],
                                    "additionalProperties": false
                                }
                            }
                        },
                        "required": ["action"],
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
                    "description": "Ask the user one or more clarification questions and wait for the answers. Use when a required detail is missing or several interpretations are possible. Do not use for confirmation of a tool call; that is handled by approvals. Prefer a small batch of questions over several round trips.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "question": {"type": "string", "description": "Single question (legacy form). Use instead of questions."},
                            "options": {
                                "type": "array",
                                "items": {"type": "string"},
                                "description": "Optional short answers for the legacy single question."
                            },
                            "questions": {
                                "type": "array",
                                "minItems": 1,
                                "maxItems": 5,
                                "description": "One to five questions answered in a single request.",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "question": {"type": "string"},
                                        "options": {
                                            "type": "array",
                                            "items": {"type": "string"},
                                            "maxItems": 10
                                        },
                                        "multi_select": {
                                            "type": "boolean",
                                            "description": "Allow several options to be selected. Requires options."
                                        }
                                    },
                                    "required": ["question"],
                                    "additionalProperties": false
                                }
                            },
                            "allow_skip": {
                                "type": "boolean",
                                "description": "Whether the user may skip the questions. Defaults to true."
                            },
                            "timeout_seconds": {
                                "type": "integer",
                                "description": "How long to wait before the questions expire (5-1800, default 1800)."
                            }
                        },
                        "anyOf": [
                            {"required": ["question"]},
                            {"required": ["questions"]}
                        ],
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
                    "description": "Control a persistent headless browser for this conversation. State (cookies, tabs and the current page) persists across calls. Navigate with open/back/forward, inspect with snapshot/console/get_images, interact with click/type/press/scroll, run JavaScript with exec, use raw CDP for DevTools inspection, handle dialogs, fill saved logins with vault, capture with screenshot/download, and manage tabs.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["open", "back", "forward", "snapshot", "click", "type", "press", "scroll", "console", "get_images", "screenshot", "download", "tabs", "tab_new", "tab_switch", "tab_close", "exec", "cdp", "dialog", "vault", "close"]},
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
                            "code": {"type": "string", "description": "JavaScript expression or statements for exec, evaluated in the page. The return value must be JSON-serializable."},
                            "method": {"type": "string", "description": "CDP method for cdp, for example DOM.getDocument or Runtime.getProperties. Network, cookie, storage and navigation methods are blocked."},
                            "params": {"type": "object", "description": "CDP parameters for cdp."},
                            "operation": {"type": "string", "enum": ["list", "once", "clear", "fill", "delete"], "description": "Dialog operation for dialog (list/once/clear) or credential operation for vault (list/fill/delete)."},
                            "accept": {"type": "boolean", "description": "For dialog once: accept the next dialog instead of dismissing it."},
                            "prompt_text": {"type": "string", "description": "Text for a prompt dialog accepted by a one-shot handler."},
                            "site": {"type": "string", "description": "Site hostname or URL for vault fill/delete, for example example.com."},
                            "username_selector": {"type": "string", "description": "Optional CSS selector overriding the saved username field."},
                            "password_selector": {"type": "string", "description": "Optional CSS selector overriding the saved password field."},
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
        schemas.extend(plugins::tool_schemas());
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
        if name.starts_with("plugin__") {
            return match plugins::execute_tool(
                name,
                arguments,
                &self.context.config,
                self.executor(),
                &context.user_id,
                &context.executor_scope(),
            )
            .await
            {
                Ok(value) => value.to_string(),
                Err(error) => json!({"error": error}).to_string(),
            };
        }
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
            "execute_code" => self.execute_code(arguments, context).await,
            "read_file" => self.read_file(arguments, context).await,
            "write_file" => self.write_file(arguments, context).await,
            "patch" => self.patch(arguments, context).await,
            "delete_file" => self.delete_file(arguments, context).await,
            "move_file" => self.move_file(arguments, context).await,
            "make_dir" => self.make_dir(arguments, context).await,
            "list_dir" => self.list_dir(arguments, context).await,
            "send_file" => self.send_file(arguments, context).await,
            "view_image" => self.view_image(arguments, context).await,
            "vision_analyze" => self.vision_analyze(arguments, context).await,
            "image_generate" => self.image_generate(arguments, context).await,
            "video_analyze" => self.video_analyze(arguments, context).await,
            "video_generate" => self.video_generate(arguments, context).await,
            "session_search" => self.session_search(arguments, context).await,
            "grep" => self.grep(arguments, context).await,
            "glob" => self.glob(arguments, context).await,
            "web_search" => self.web_search(arguments).await,
            "web_extract" => self.web_extract(arguments).await,
            "skills_list" => self.skills_list(context).await,
            "skill_view" => self.skill_view(arguments, context).await,
            "skill_manage" => self.skill_manage(arguments, context).await,
            "manage_connections" => self.manage_connections(arguments, context).await,
            "manage_catalog" => self.manage_catalog(arguments, context).await,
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
            // must never fall through to direct execution. Malformed calls
            // reach this arm and get a useful validation error instead of an
            // unanswerable approval request.
            "ask_user" => Err(match super::clarification::normalize(arguments) {
                Err(error) => format!("invalid ask_user call: {error}"),
                Ok(_) => "ask_user must be resolved through the approval flow".into(),
            }),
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
        if action == "vault" {
            return self.browser_vault(arguments, context, session).await;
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
            "exec" => {
                let code = arguments
                    .get("code")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("code is required")?;
                if code.chars().count() > MAX_EXEC_CODE_CHARS {
                    return Err(format!(
                        "code is too long (max {MAX_EXEC_CODE_CHARS} chars)"
                    ));
                }
                payload["code"] = json!(code);
            }
            "cdp" => {
                let method = arguments
                    .get("method")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("method is required")?;
                if !BROWSER_CDP_METHODS.contains(&method) {
                    return Err(format!("CDP method is not allowed: {method}"));
                }
                let params = match arguments.get("params") {
                    Some(value) if value.is_object() => value.clone(),
                    None => json!({}),
                    _ => return Err("params must be an object".into()),
                };
                if params.to_string().len() > MAX_CDP_PARAMS_CHARS {
                    return Err("params are too large".into());
                }
                payload["method"] = json!(method);
                payload["params"] = params;
            }
            "dialog" => {
                let operation = arguments
                    .get("operation")
                    .and_then(Value::as_str)
                    .unwrap_or("list");
                if !["list", "once", "clear"].contains(&operation) {
                    return Err("dialog operation must be list, once or clear".into());
                }
                payload["operation"] = json!(operation);
                if operation == "once" {
                    payload["accept"] = json!(
                        arguments
                            .get("accept")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                    );
                    if let Some(text) = arguments.get("prompt_text").and_then(Value::as_str) {
                        if text.chars().count() > 4_000 {
                            return Err("prompt_text is too long".into());
                        }
                        payload["prompt_text"] = json!(text);
                    }
                }
                if operation == "list" {
                    let limit = arguments
                        .get("limit")
                        .and_then(Value::as_u64)
                        .unwrap_or(20)
                        .clamp(1, 100);
                    payload["limit"] = json!(limit);
                }
            }
            "close" => {}
            _ => {
                return Err(
                    "action must be open, back, forward, snapshot, click, type, press, scroll, console, get_images, screenshot, download, tabs, tab_new, tab_switch, tab_close, exec, cdp, dialog, vault or close".into(),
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

    /// Browser credential operations. Passwords are decrypted only for the
    /// duration of a fill action and are never returned to the model.
    async fn browser_vault(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
        session: &str,
    ) -> Result<Value, String> {
        let secrets = SecretStore::new(
            self.context.db.clone(),
            self.context.config.secrets_key.as_deref(),
            self.context.config.secrets_key_previous.as_deref(),
        );
        if !secrets.enabled() {
            return Err("browser vault is disabled; set SECRETS_KEY".into());
        }
        let operation = arguments
            .get("operation")
            .and_then(Value::as_str)
            .unwrap_or("list");
        match operation {
            "list" => {
                let credentials = browser_credentials::list(&secrets, &context.user_id).await?;
                Ok(json!({"credentials": credentials}))
            }
            "delete" => {
                let site = arguments
                    .get("site")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("site is required for vault delete")?;
                let deleted = browser_credentials::delete(&secrets, &context.user_id, site).await?;
                Ok(json!({"site": browser_credentials::normalize_site(site)?, "deleted": deleted}))
            }
            "fill" => {
                let site = arguments
                    .get("site")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("site is required for vault fill")?;
                let Some(credential) =
                    browser_credentials::get(&secrets, &context.user_id, site).await?
                else {
                    return Err(format!(
                        "no saved browser credential for {}",
                        browser_credentials::normalize_site(site)?
                    ));
                };
                let mut payload = json!({
                    "action": "vault_fill",
                    "session": session,
                    "site": credential.site,
                    "username": credential.username,
                    "password": credential.password,
                    "submit": arguments.get("submit").and_then(Value::as_bool).unwrap_or(false),
                });
                if let Some(scheme) = credential.scheme.as_deref() {
                    payload["scheme"] = json!(scheme);
                }
                if let Some(port) = credential.port {
                    payload["port"] = json!(port);
                }
                let username_selector = arguments
                    .get("username_selector")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .or(credential.username_selector);
                let password_selector = arguments
                    .get("password_selector")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .or(credential.password_selector);
                if let Some(selector) = username_selector {
                    payload["username_selector"] = json!(selector);
                }
                if let Some(selector) = password_selector {
                    payload["password_selector"] = json!(selector);
                }
                self.context.executor.browser(payload).await
            }
            "save" => Err(
                "save browser credentials through PUT /v1/browser/credentials so the password never enters the conversation".into(),
            ),
            other => Err(format!("unknown vault operation: {other}")),
        }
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

    async fn execute_code(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let code = arguments
            .get("code")
            .and_then(Value::as_str)
            .ok_or("code is required")?;
        if code.trim().is_empty() {
            return Err("code is required".into());
        }
        if code.chars().count() > MAX_EXECUTE_CODE_CHARS {
            return Err(format!(
                "code is too large (max {MAX_EXECUTE_CODE_CHARS} chars)"
            ));
        }
        let language = arguments
            .get("language")
            .and_then(Value::as_str)
            .unwrap_or("python");
        if language != "python" && language != "python3" {
            return Err("only Python executes are supported".into());
        }
        // Hardline commands are refused even when approvals are disabled. The
        // script itself can call os.system(), so apply the same literal screen
        // to the code before running it (defense in depth; obfuscated variants
        // still rely on the executor sandbox).
        if let Some(reason) =
            crate::agent::policy::hardline_violation("shell", &json!({"command": code}))
        {
            return Err(format!("code is refused by hardline policy: {reason}"));
        }
        let timeout_seconds = arguments
            .get("timeout_seconds")
            .and_then(Value::as_u64)
            .unwrap_or(60)
            .clamp(1, 300);
        let token = format!("exec-{}", uuid::Uuid::new_v4().simple());
        let bridge = ExecuteCodeBridge {
            registry: self.clone(),
            context: context.clone(),
            token: token.clone(),
            calls: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            edited: Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let app = axum::Router::new()
            .route("/call", axum::routing::post(execute_code_bridge))
            .layer(axum::extract::DefaultBodyLimit::max(2 * 1024 * 1024))
            .with_state(bridge.clone());
        // The executor may run in a separate container. Loopback is the safe
        // default; an operator-set hostname makes the ephemeral bridge
        // reachable on the container network (still token-authenticated).
        let bridge_host = self
            .context
            .config
            .execute_code_bridge_host
            .trim()
            .to_ascii_lowercase();
        if bridge_host.is_empty()
            || bridge_host.len() > 253
            || !bridge_host
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
        {
            return Err("EXECUTE_CODE_BRIDGE_HOST must be a hostname or IPv4 address".into());
        }
        let loopback = matches!(bridge_host.as_str(), "127.0.0.1" | "localhost");
        let listen_host = if loopback { "127.0.0.1" } else { "0.0.0.0" };
        let listener = tokio::net::TcpListener::bind((listen_host, 0))
            .await
            .map_err(|error| format!("failed to start execute_code bridge: {error}"))?;
        let address = listener
            .local_addr()
            .map_err(|error| format!("failed to read bridge address: {error}"))?;
        let bridge_url_host = if loopback {
            "127.0.0.1"
        } else {
            bridge_host.as_str()
        };
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = shutdown_rx.await;
                })
                .await;
        });
        let script = format!("{PYTHON_TOOL_PRELUDE}\n{code}");
        let result = self
            .context
            .executor
            .execute_code(
                &context.executor_scope(),
                &script,
                timeout_seconds,
                &format!("http://{bridge_url_host}:{}", address.port()),
                &token,
            )
            .await;
        let _ = shutdown_tx.send(());
        let _ = server.await;
        let value = result?;
        let text = |key: &str, limit: usize| {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .chars()
                .take(limit)
                .collect::<String>()
        };
        let edited_paths = bridge
            .edited
            .lock()
            .map(|edited| edited.clone())
            .unwrap_or_default();
        Ok(json!({
            "stdout": text("stdout", MAX_EXECUTE_CODE_STDOUT_CHARS),
            "stderr": text("stderr", MAX_EXECUTE_CODE_STDERR_CHARS),
            "exit_code": value.get("exit_code").cloned().unwrap_or(Value::Null),
            "timed_out": value.get("timed_out").and_then(Value::as_bool).unwrap_or(false),
            "truncated": value.get("truncated").and_then(Value::as_bool).unwrap_or(false),
            "tool_calls": bridge.calls.load(std::sync::atomic::Ordering::SeqCst),
            "edited_paths": edited_paths,
            "timeout_seconds": timeout_seconds,
        }))
    }

    /// Dispatch used by the `execute_code` bridge. Keeping this match separate
    /// from [`Self::execute_in_context`] both enforces the allowlist and stops
    /// the async type from recursively containing `execute_code` itself.
    async fn execute_bridge_tool(
        &self,
        name: &str,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> String {
        let result = match name {
            "shell" => self.shell(arguments, context).await,
            "read_file" => self.read_file(arguments, context).await,
            "write_file" => self.write_file(arguments, context).await,
            "patch" => self.patch(arguments, context).await,
            "list_dir" => self.list_dir(arguments, context).await,
            "grep" => self.grep(arguments, context).await,
            "glob" => self.glob(arguments, context).await,
            "web_search" => self.web_search(arguments).await,
            "web_extract" => self.web_extract(arguments).await,
            "session_search" => self.session_search(arguments, context).await,
            "view_image" => self.view_image(arguments, context).await,
            other => Err(format!("tool '{other}' is not available to execute_code")),
        };
        match result {
            Ok(value) => value.to_string(),
            Err(error) => json!({"error": error}).to_string(),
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

    /// Prefer the process-wide router so OAuth-registered providers are
    /// visible to auxiliary calls; fall back to a config-only router in unit
    /// tests and before the runtime is attached.
    fn provider_router(&self) -> Arc<ProviderRouter> {
        self.runtime
            .get()
            .map(|runtime| runtime.providers.clone())
            .unwrap_or_else(|| ProviderRouter::new(&self.context.config))
    }

    /// Resolve the provider/model a bot uses for its main chat route.
    async fn base_tool_model(&self, context: &ToolCallContext) -> (String, String) {
        let mut provider = self.context.config.model_provider.clone();
        let mut model: Option<String> = None;
        if let Ok(Some(raw)) = sqlx::query_scalar::<_, String>(
            "SELECT settings_json FROM bots WHERE id = ? AND user_id = ?",
        )
        .bind(&context.bot_id)
        .bind(&context.user_id)
        .fetch_optional(&self.context.db)
        .await
        {
            if let Ok(Value::Object(settings)) = serde_json::from_str::<Value>(&raw) {
                if let Some(value) = settings
                    .get("model_provider")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    provider = value.to_string();
                }
                model = settings
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty() && *value != "mock-1")
                    .map(str::to_string);
            }
        }
        if let Ok(settings) =
            crate::services::settings::raw_user_settings(&self.context.db, &context.user_id).await
        {
            if model.is_none() {
                model = settings
                    .get("model")
                    .map(|value| value.trim())
                    .filter(|value| !value.is_empty() && *value != "mock-1")
                    .map(str::to_string);
            }
            if let Some(value) = settings
                .get("model_provider")
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
            {
                if provider == self.context.config.model_provider {
                    provider = value.to_string();
                }
            }
        }
        let providers = self.provider_router();
        let model = model
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty() && value != "mock-1")
            .or_else(|| providers.default_model(&provider))
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_default();
        (provider, model)
    }

    /// Resolve the provider/model reported for auxiliary multimodal calls.
    async fn tool_model(&self, context: &ToolCallContext) -> (String, String) {
        let (mut provider, mut model) = self.base_tool_model(context).await;
        if let Some(vision_provider) = self.context.config.vision_provider.as_deref() {
            provider = vision_provider.to_string();
            model = self
                .context
                .config
                .vision_model
                .clone()
                .or_else(|| self.provider_router().default_model(&provider))
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_default();
        } else if let Some(vision_model) = self.context.config.vision_model.as_deref() {
            model = vision_model.to_string();
        }
        (provider, model)
    }

    fn sniff_image_mime(data: &[u8]) -> Option<&'static str> {
        if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some("image/png")
        } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
            Some("image/jpeg")
        } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
            Some("image/gif")
        } else if data.len() > 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
            Some("image/webp")
        } else {
            None
        }
    }

    async fn fetch_media(
        &self,
        url: &str,
        max_bytes: usize,
        allow_video: bool,
    ) -> Result<(String, Vec<u8>), String> {
        let parsed = reqwest::Url::parse(url).map_err(|error| format!("invalid URL: {error}"))?;
        // Follow redirects manually so every hop passes the SSRF/blocklist
        // check and is pinned to the addresses that were validated.
        let mut current_url = parsed;
        let mut response = None;
        for _ in 0..=5 {
            let client = public_client(
                &current_url,
                self.context.config.allow_private_urls,
                &self.context.config.web_blocklist,
                Duration::from_secs(120),
            )
            .await?;
            let current = client
                .get(current_url.clone())
                .send()
                .await
                .map_err(|error| format!("download failed: {error}"))?;
            if current.status().is_redirection() {
                let location = current
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or("download redirect without location")?;
                current_url = current_url
                    .join(location)
                    .map_err(|error| format!("invalid redirect: {error}"))?;
                continue;
            }
            response = Some(current);
            break;
        }
        let response = response.ok_or("download failed: too many redirects")?;
        if !response.status().is_success() {
            return Err(format!("download failed: HTTP {}", response.status()));
        }
        if let Some(length) = response.content_length() {
            if length as usize > max_bytes {
                return Err(format!("media is larger than {} bytes", max_bytes));
            }
        }
        let mut response = response;
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string();
        // Stream the body and abort as soon as the cap is crossed. A missing
        // or forged content-length must not let a model-supplied URL exhaust
        // memory.
        let mut data = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| format!("download failed: {error}"))?
        {
            if data.len() + chunk.len() > max_bytes {
                return Err(format!("media is larger than {} bytes", max_bytes));
            }
            data.extend_from_slice(&chunk);
        }
        let mime = if IMAGE_MIMES.contains(&content_type.as_str()) {
            content_type
        } else if let Some(sniffed) = Self::sniff_image_mime(&data) {
            sniffed.to_string()
        } else if allow_video
            && (content_type.starts_with("video/") || content_type == "application/octet-stream")
        {
            content_type
        } else {
            return Err(format!("unsupported media type: {content_type}"));
        };
        Ok((mime, data))
    }

    /// Load an image from file_id, workspace path or public URL.
    async fn vision_image(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<(ImageInput, String), String> {
        let raw = |key: &str| {
            arguments
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let file_id = raw("file_id");
        let path = raw("path").or_else(|| raw("image_path"));
        let url = raw("image_url");
        let sources = [file_id.is_some(), path.is_some(), url.is_some()]
            .into_iter()
            .filter(|value| *value)
            .count();
        if sources != 1 {
            return Err("provide exactly one of path, file_id or image_url".into());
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
            return Ok((
                ImageInput {
                    mime,
                    data_base64: STANDARD.encode(&data),
                },
                name,
            ));
        }
        if let Some(path) = path {
            let image = self
                .context
                .executor
                .read_image(&context.executor_scope(), path)
                .await?;
            let mime = image
                .get("mime")
                .and_then(Value::as_str)
                .ok_or("executor did not return an image mime type")?
                .to_string();
            if !IMAGE_MIMES.contains(&mime.as_str()) {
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
            return Ok((image_input(mime, data), name));
        }
        let url = url.unwrap_or_default();
        let (mime, data) = self.fetch_media(url, MAX_VIEW_IMAGE_BYTES, false).await?;
        let name = url
            .rsplit('/')
            .find(|segment| !segment.is_empty())
            .unwrap_or("remote-image")
            .split('?')
            .next()
            .unwrap_or("remote-image")
            .to_string();
        Ok((image_input(mime, data), name))
    }

    async fn analyze_image(
        &self,
        context: &ToolCallContext,
        image: ImageInput,
        prompt: &str,
    ) -> Result<String, String> {
        let (primary_provider, primary_model) = self.base_tool_model(context).await;
        let routes = crate::agent::runtime::auxiliary_route_list(
            self.context.config.vision_provider.as_deref(),
            self.context.config.vision_model.as_deref(),
            self.context.config.vision_fallback_provider.as_deref(),
            self.context.config.vision_fallback_model.as_deref(),
            &primary_provider,
            &primary_model,
        );
        let providers = self.provider_router();
        let mut errors = vec![];
        for (provider_name, model) in routes {
            if !providers.is_available(&provider_name) {
                errors.push(format!(
                    "vision provider '{provider_name}' is not configured"
                ));
                continue;
            }
            match Self::analyze_image_with(
                &providers,
                &provider_name,
                &model,
                image.clone(),
                prompt,
            )
            .await
            {
                Ok(text) => return Ok(text),
                Err(error) => errors.push(error),
            }
        }
        Err(errors
            .into_iter()
            .next()
            .unwrap_or_else(|| "vision is not configured".into()))
    }

    async fn analyze_image_with(
        providers: &ProviderRouter,
        provider_name: &str,
        model: &str,
        image: ImageInput,
        prompt: &str,
    ) -> Result<String, String> {
        let provider = providers.get(provider_name);
        let message = Message {
            images: vec![image],
            ..Message::user(prompt)
        };
        let (tx, mut rx) = mpsc::channel::<ProviderEvent>(32);
        let model_for_task = model.to_string();
        let task = tokio::spawn(async move {
            provider
                .stream(vec![message], vec![], &model_for_task, tx)
                .await
        });
        let mut text = String::new();
        let deadline = tokio::time::sleep(Duration::from_secs(120));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline => {
                    task.abort();
                    return Err("vision request timed out".into());
                }
                event = rx.recv() => {
                    match event {
                        Some(ProviderEvent::Text(delta)) => text.push_str(&delta),
                        Some(ProviderEvent::Done) | None => break,
                        _ => {}
                    }
                }
            }
        }
        let _ = task.await;
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err("vision model returned an empty response".into());
        }
        Ok(text.chars().take(20_000).collect())
    }

    async fn vision_analyze(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let (image, name) = self.vision_image(arguments, context).await?;
        let prompt = arguments
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("Describe this image in detail. Transcribe visible text, explain charts and note anything unusual.")
            .chars()
            .take(4_000)
            .collect::<String>();
        let (provider, model) = self.tool_model(context).await;
        let analysis = self.analyze_image(context, image, &prompt).await?;
        Ok(json!({
            "analysis": analysis,
            "image": name,
            "provider": provider,
            "model": model,
        }))
    }

    async fn image_generate(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let prompt = arguments
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or("prompt is required")?;
        if prompt.chars().count() > 4_000 {
            return Err("prompt is too large (max 4000 chars)".into());
        }
        let size = arguments
            .get("size")
            .and_then(Value::as_str)
            .filter(|value| ["auto", "1024x1024", "1536x1024", "1024x1536"].contains(value))
            .unwrap_or("1024x1024");
        let image_url = arguments.get("image_url").and_then(Value::as_str);
        let references: Vec<String> = arguments
            .get("reference_image_urls")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .take(4)
                    .collect()
            })
            .unwrap_or_default();
        if image_url.is_some() && !references.is_empty() {
            return Err("use image_url or reference_image_urls, not both".into());
        }
        let mut uploads: Vec<(String, Vec<u8>)> = Vec::new();
        if let Some(url) = image_url {
            uploads.push(self.fetch_media(url, 10 * 1024 * 1024, false).await?);
        }
        for url in &references {
            uploads.push(self.fetch_media(url, 10 * 1024 * 1024, false).await?);
        }
        if self.context.config.image_provider == "fal" {
            return self
                .image_generate_fal(prompt, size, uploads, context)
                .await;
        }
        let keys = self.context.config.openai_keys();
        if keys.is_empty() {
            return Err(
                "image_generate requires OPENAI_API_KEY (or an OpenAI-compatible image endpoint)"
                    .into(),
            );
        }
        let endpoint = if image_url.is_some() || !references.is_empty() {
            format!(
                "{}/images/edits",
                self.context.config.openai_base_url.trim_end_matches('/')
            )
        } else {
            format!(
                "{}/images/generations",
                self.context.config.openai_base_url.trim_end_matches('/')
            )
        };
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(180))
            .build()
            .map_err(|error| error.to_string())?;
        let model = self.context.config.openai_image_model.clone();
        let mut last_error = String::new();
        let mut payload: Option<Value> = None;
        for key in ApiKeyRing::new(keys).order() {
            let request = if uploads.is_empty() {
                client.post(&endpoint).bearer_auth(&key).json(&json!({
                    "model": model,
                    "prompt": prompt,
                    "n": 1,
                    "size": size,
                }))
            } else {
                let mut form = reqwest::multipart::Form::new()
                    .text("model", model.clone())
                    .text("prompt", prompt.to_string())
                    .text("n", "1");
                if size != "auto" {
                    form = form.text("size", size.to_string());
                }
                for (index, (mime, data)) in uploads.iter().enumerate() {
                    let extension = mime.rsplit('/').next().unwrap_or("png");
                    let part = reqwest::multipart::Part::bytes(data.clone())
                        .file_name(format!("image-{index}.{extension}"))
                        .mime_str(mime)
                        .map_err(|error| error.to_string())?;
                    form = if index == 0 {
                        form.part("image", part)
                    } else {
                        form.part("image[]", part)
                    };
                }
                client.post(&endpoint).bearer_auth(&key).multipart(form)
            };
            let response = request.send().await.map_err(|error| error.to_string())?;
            let status = response.status();
            let body: Value = response
                .json()
                .await
                .unwrap_or_else(|_| json!({"error": {"message": "invalid image response"}}));
            if status.is_success() {
                payload = Some(body);
                break;
            }
            last_error = format!("image API returned {status}: {body}");
            if !should_rotate_key(status) {
                break;
            }
        }
        let payload = payload.ok_or(last_error)?;
        let item = payload
            .get("data")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .ok_or("image API returned no data")?;
        let (mime, data) = if let Some(encoded) = item.get("b64_json").and_then(Value::as_str) {
            let data = STANDARD
                .decode(encoded)
                .map_err(|error| format!("invalid image data: {error}"))?;
            ("image/png".to_string(), data)
        } else if let Some(url) = item.get("url").and_then(Value::as_str) {
            self.fetch_media(url, 10 * 1024 * 1024, false).await?
        } else {
            return Err("image API returned neither b64_json nor url".into());
        };
        let name = format!("generated-{}.png", uuid::Uuid::new_v4().simple());
        let file = self.store_file(context, &name, &mime, &data).await?;
        Ok(json!({
            "file": file,
            "prompt": prompt,
            "provider": "openai",
            "model": model,
            "revised_prompt": item.get("revised_prompt").cloned().unwrap_or(Value::Null),
        }))
    }

    /// fal.ai image generation and editing. The sync `fal.run` endpoint is
    /// used instead of the queue API so the tool can return within one call.
    async fn image_generate_fal(
        &self,
        prompt: &str,
        size: &str,
        uploads: Vec<(String, Vec<u8>)>,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let key = self
            .context
            .config
            .fal_key
            .as_deref()
            .filter(|key| !key.trim().is_empty())
            .ok_or("image provider 'fal' requires FAL_KEY")?;
        let model = self.context.config.fal_image_model.clone();
        let image_size = match size {
            "1536x1024" => "landscape_4_3",
            "1024x1536" => "portrait_4_3",
            _ => "square_hd",
        };
        let mut payload = json!({
            "prompt": prompt,
            "num_images": 1,
            "image_size": image_size,
        });
        if !uploads.is_empty() {
            let urls: Vec<String> = uploads
                .iter()
                .map(|(mime, data)| format!("data:{mime};base64,{}", STANDARD.encode(data)))
                .collect();
            payload["image_urls"] = json!(urls);
        }
        let endpoint = format!(
            "{}/{}",
            self.context.config.fal_base_url.trim_end_matches('/'),
            model.trim_start_matches('/')
        );
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(180))
            .build()
            .map_err(|error| error.to_string())?;
        let response = client
            .post(&endpoint)
            .header("authorization", format!("Key {key}"))
            .json(&payload)
            .send()
            .await
            .map_err(|error| format!("fal request failed: {error}"))?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .unwrap_or_else(|_| json!({"error": "invalid fal response"}));
        if !status.is_success() {
            let text: String = body.to_string().chars().take(2_000).collect();
            return Err(format!("fal returned {status}: {text}"));
        }
        let image = body
            .get("images")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .or_else(|| body.get("image"))
            .ok_or("fal returned no image")?;
        let (mime, data) = if let Some(url) = image.get("url").and_then(Value::as_str) {
            self.fetch_media(url, 10 * 1024 * 1024, false).await?
        } else if let Some(encoded) = image.get("b64_json").and_then(Value::as_str) {
            let data = STANDARD
                .decode(encoded)
                .map_err(|error| format!("invalid fal image data: {error}"))?;
            ("image/png".to_string(), data)
        } else {
            return Err("fal returned neither url nor b64_json".into());
        };
        let name = format!("generated-{}.png", uuid::Uuid::new_v4().simple());
        let file = self.store_file(context, &name, &mime, &data).await?;
        Ok(json!({
            "file": file,
            "prompt": prompt,
            "provider": "fal",
            "model": model,
        }))
    }

    fn shell_quote(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }

    /// Remove temporary media paths even when a later ffmpeg/vision step
    /// fails, so a rejected download cannot accumulate in the workspace.
    async fn cleanup_media(&self, scope: &str, paths: &[String]) {
        if paths.is_empty() {
            return;
        }
        let quoted = paths
            .iter()
            .map(|path| Self::shell_quote(path))
            .collect::<Vec<_>>()
            .join(" ");
        let _ = self
            .context
            .executor
            .exec(scope, &format!("rm -rf -- {quoted}"), None, 30)
            .await;
    }

    async fn video_analyze(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let url = arguments
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if path.is_some() == url.is_some() {
            return Err("provide exactly one of path or url".into());
        }
        let max_frames = arguments
            .get("max_frames")
            .and_then(Value::as_u64)
            .unwrap_or(6)
            .clamp(1, 8) as usize;
        let prompt = arguments
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("Describe what is happening, including people, objects, text, scene changes and any notable events.")
            .chars()
            .take(4_000)
            .collect::<String>();
        let scope = context.executor_scope();
        let mut cleanup: Vec<String> = Vec::new();
        let video_path = if let Some(path) = path {
            path.to_string()
        } else {
            let (mime, data) = self
                .fetch_media(url.unwrap_or_default(), 64 * 1024 * 1024, true)
                .await?;
            let extension = match mime.as_str() {
                "video/webm" => "webm",
                "video/quicktime" => "mov",
                "video/x-matroska" => "mkv",
                _ => "mp4",
            };
            let name = format!(".wency-media/{}.{extension}", uuid::Uuid::new_v4().simple());
            self.context
                .executor
                .write_base64(&scope, &name, &STANDARD.encode(&data))
                .await?;
            cleanup.push(name.clone());
            name
        };
        // Canonicalize through the executor guard before handing the path to
        // ffmpeg. Shell quoting alone does not stop `../`, symlinks to another
        // tenant, or an `http://` input that ffmpeg would treat as a URL.
        let video_path = match self
            .context
            .executor
            .resolve_path(&scope, &video_path, true)
            .await
        {
            Ok(path) => path,
            Err(error) => {
                self.cleanup_media(&scope, &cleanup).await;
                return Err(error);
            }
        };
        let probe = self
            .context
            .executor
            .exec(
                &scope,
                &format!(
                    "ffprobe -protocol_whitelist file -v error -show_entries format=duration,size -of json -- {}",
                    Self::shell_quote(&video_path)
                ),
                None,
                60,
            )
            .await
            .map_err(|error| format!("ffprobe failed: {error}"))?;
        if probe.get("exit_code").and_then(Value::as_i64) != Some(0) {
            self.cleanup_media(&scope, &cleanup).await;
            return Err(format!(
                "ffprobe failed: {}",
                probe
                    .get("stderr")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
            ));
        }
        let metadata: Value = probe
            .get("stdout")
            .and_then(Value::as_str)
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or_else(|| json!({}));
        let duration: f64 = metadata
            .get("format")
            .and_then(|format| format.get("duration"))
            .and_then(Value::as_str)
            .and_then(|value| value.parse().ok())
            .unwrap_or(0.0);
        let directory = format!(".wency-frames/{}", uuid::Uuid::new_v4().simple());
        let fps = if duration > 0.0 {
            (max_frames as f64 / duration).clamp(0.05, 1.0)
        } else {
            0.5
        };
        let command = format!(
            "mkdir -p {dir} && ffmpeg -protocol_whitelist file -v error -y -i {video} -vf {filter} -frames:v {frames} {dir}/frame-%02d.jpg",
            dir = Self::shell_quote(&directory),
            video = Self::shell_quote(&video_path),
            filter = Self::shell_quote(&format!("fps={fps:.4}")),
            frames = max_frames,
        );
        let extracted = self
            .context
            .executor
            .exec(&scope, &command, None, 180)
            .await
            .map_err(|error| format!("ffmpeg failed: {error}"))?;
        cleanup.push(directory.clone());
        if extracted.get("exit_code").and_then(Value::as_i64) != Some(0) {
            self.cleanup_media(&scope, &cleanup).await;
            return Err(format!(
                "ffmpeg failed: {}",
                extracted
                    .get("stderr")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
            ));
        }
        let frames = match self
            .context
            .executor
            .glob(&scope, &format!("{directory}/*.jpg"), ".", 20)
            .await
        {
            Ok(frames) => frames,
            Err(error) => {
                self.cleanup_media(&scope, &cleanup).await;
                return Err(error);
            }
        };
        let mut paths: Vec<String> = frames
            .get("matches")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        paths.sort();
        paths.truncate(max_frames);
        let mut analyses = Vec::new();
        for (index, frame) in paths.iter().enumerate() {
            let image = self
                .context
                .executor
                .read_image(&scope, frame)
                .await
                .ok()
                .and_then(|value| {
                    let mime = value.get("mime").and_then(Value::as_str)?.to_string();
                    let encoded = value.get("data_base64").and_then(Value::as_str)?;
                    let data = STANDARD.decode(encoded).ok()?;
                    Some(image_input(mime, data))
                });
            let Some(image) = image else {
                continue;
            };
            let timestamp = if duration > 0.0 {
                duration * (index as f64 + 0.5) / paths.len().max(1) as f64
            } else {
                0.0
            };
            let frame_prompt = format!(
                "This is frame {} of {} sampled at about {:.1}s from a video. {}",
                index + 1,
                paths.len(),
                timestamp,
                prompt
            );
            if let Ok(analysis) = self.analyze_image(context, image, &frame_prompt).await {
                analyses.push(json!({
                    "timestamp_seconds": (timestamp * 10.0).round() / 10.0,
                    "analysis": analysis,
                }));
            }
        }
        let _ = self.cleanup_media(&scope, &cleanup).await;
        Ok(json!({
            "video": video_path,
            "duration_seconds": duration,
            "size_bytes": metadata.get("format").and_then(|format| format.get("size")).cloned().unwrap_or(Value::Null),
            "frames_analyzed": analyses.len(),
            "frames": analyses,
        }))
    }

    async fn video_generate(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let prompt = arguments
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or("prompt is required")?;
        if prompt.chars().count() > 4_000 {
            return Err("prompt is too large (max 4000 chars)".into());
        }
        let operation = arguments
            .get("operation")
            .and_then(Value::as_str)
            .unwrap_or("generate");
        if !["generate", "edit", "extend"].contains(&operation) {
            return Err("operation must be generate, edit or extend".into());
        }
        let video_url = arguments
            .get("video_url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if operation != "generate" && video_url.is_none() {
            return Err("video_url is required for edit or extend".into());
        }
        let image_url = arguments.get("image_url").and_then(Value::as_str);
        let use_xai = match self.context.config.video_provider.as_str() {
            "xai" => true,
            "generic" => false,
            _ => {
                self.context.config.xai_api_key.is_some()
                    && self.context.config.video_generation_url.is_none()
            }
        };
        if use_xai {
            return self
                .video_generate_xai(prompt, operation, video_url, image_url, context)
                .await;
        }
        if operation != "generate" {
            return Err(
                "video edit/extend requires the xAI provider; set VIDEO_PROVIDER=xai and XAI_API_KEY"
                    .into(),
            );
        }
        let Some(endpoint) = self.context.config.video_generation_url.clone() else {
            return Err(
                "video_generate is not configured; set VIDEO_GENERATION_URL, or XAI_API_KEY with VIDEO_PROVIDER=xai".into(),
            );
        };
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|error| error.to_string())?;
        let mut request = client.post(&endpoint).json(&json!({
            "model": self.context.config.video_generation_model,
            "prompt": prompt,
            "image_url": image_url,
        }));
        if let Some(key) = self.context.config.video_generation_api_key.as_deref() {
            request = request.bearer_auth(key);
        }
        let response = request.send().await.map_err(|error| error.to_string())?;
        let status = response.status();
        let payload: Value = response.json().await.map_err(|error| error.to_string())?;
        if !status.is_success() {
            return Err(format!("video API returned {status}: {payload}"));
        }
        let mime = payload
            .get("mime")
            .and_then(Value::as_str)
            .unwrap_or("video/mp4")
            .to_string();
        if !mime.starts_with("video/") {
            return Err(format!("video API returned unsupported mime: {mime}"));
        }
        let data = if let Some(encoded) = payload.get("data_base64").and_then(Value::as_str) {
            STANDARD
                .decode(encoded)
                .map_err(|error| format!("invalid video data: {error}"))?
        } else if let Some(url) = payload.get("url").and_then(Value::as_str) {
            self.fetch_media(url, 128 * 1024 * 1024, true).await?.1
        } else {
            return Err("video API returned neither url nor data_base64".into());
        };
        let extension = match mime.as_str() {
            "video/webm" => "webm",
            "video/quicktime" => "mov",
            _ => "mp4",
        };
        let name = format!("generated-{}.{}", uuid::Uuid::new_v4().simple(), extension);
        let file = self.store_file(context, &name, &mime, &data).await?;
        Ok(json!({
            "file": file,
            "prompt": prompt,
            "provider": "generic",
            "model": self.context.config.video_generation_model,
        }))
    }

    /// xAI video generation, editing and extension. The API is asynchronous:
    /// submit a job, poll `/videos/{request_id}` and download the result.
    async fn video_generate_xai(
        &self,
        prompt: &str,
        operation: &str,
        video_url: Option<&str>,
        image_url: Option<&str>,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let key = self
            .context
            .config
            .xai_api_key
            .as_deref()
            .filter(|key| !key.trim().is_empty())
            .ok_or("video provider 'xai' requires XAI_API_KEY")?;
        for url in [video_url, image_url].into_iter().flatten() {
            let parsed =
                reqwest::Url::parse(url).map_err(|error| format!("invalid media URL: {error}"))?;
            ensure_public_url(
                &parsed,
                self.context.config.allow_private_urls,
                &self.context.config.web_blocklist,
            )
            .await?;
        }
        let base = self.context.config.xai_base_url.trim_end_matches('/');
        let path = match operation {
            "edit" => "/videos/edits",
            "extend" => "/videos/extensions",
            _ => "/videos/generations",
        };
        let mut body = json!({
            "model": self.context.config.xai_video_model,
            "prompt": prompt,
        });
        if let Some(url) = image_url {
            body["image_url"] = json!(url);
        }
        if let Some(url) = video_url {
            body["video_url"] = json!(url);
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|error| error.to_string())?;
        let response = client
            .post(format!("{base}{path}"))
            .bearer_auth(key)
            .json(&body)
            .send()
            .await
            .map_err(|error| format!("xAI video request failed: {error}"))?;
        let status = response.status();
        let submitted: Value = response
            .json()
            .await
            .unwrap_or_else(|_| json!({"error": "invalid xAI response"}));
        if !status.is_success() {
            let text: String = submitted.to_string().chars().take(2_000).collect();
            return Err(format!("xAI video API returned {status}: {text}"));
        }
        let request_id = submitted
            .get("request_id")
            .or_else(|| submitted.get("id"))
            .and_then(Value::as_str)
            .ok_or("xAI video API returned no request_id")?;
        let deadline = std::time::Instant::now() + Duration::from_secs(300);
        let result = loop {
            if std::time::Instant::now() >= deadline {
                return Err("xAI video generation timed out after 300s".into());
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
            let response = client
                .get(format!("{base}/videos/{request_id}"))
                .bearer_auth(key)
                .send()
                .await
                .map_err(|error| format!("xAI video poll failed: {error}"))?;
            let status = response.status();
            let payload: Value = response
                .json()
                .await
                .unwrap_or_else(|_| json!({"error": "invalid xAI response"}));
            if !status.is_success() {
                let text: String = payload.to_string().chars().take(2_000).collect();
                return Err(format!("xAI video poll returned {status}: {text}"));
            }
            let state = payload
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase();
            match state.as_str() {
                "done" | "completed" | "succeeded" | "success" => {
                    break payload;
                }
                "failed" | "error" | "cancelled" | "canceled" => {
                    let text: String = payload.to_string().chars().take(2_000).collect();
                    return Err(format!("xAI video generation failed: {text}"));
                }
                _ => continue,
            }
        };
        let url = result
            .get("video_url")
            .or_else(|| result.get("url"))
            .or_else(|| result.get("output").and_then(|value| value.get("url")))
            .or_else(|| result.get("video").and_then(|value| value.get("url")))
            .or_else(|| {
                result
                    .get("data")
                    .and_then(Value::as_array)
                    .and_then(|items| items.first())
                    .and_then(|item| item.get("url"))
            })
            .and_then(Value::as_str)
            .ok_or("xAI video result contained no URL")?;
        let (mime, data) = self.fetch_media(url, 128 * 1024 * 1024, true).await?;
        let extension = match mime.as_str() {
            "video/webm" => "webm",
            "video/quicktime" => "mov",
            _ => "mp4",
        };
        let name = format!("generated-{}.{}", uuid::Uuid::new_v4().simple(), extension);
        let file = self.store_file(context, &name, &mime, &data).await?;
        Ok(json!({
            "file": file,
            "prompt": prompt,
            "provider": "xai",
            "operation": operation,
            "model": self.context.config.xai_video_model,
            "request_id": request_id,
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

        let mut response = None;
        for _ in 0..4 {
            let client = public_client(
                &url,
                self.context.config.allow_private_urls,
                &self.context.config.web_blocklist,
                Duration::from_secs(20),
            )
            .await?;
            let current = client
                .get(url.clone())
                .header(reqwest::header::USER_AGENT, "personal-agent/0.1")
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
        let result = match action {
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
                json!({"name": skill.name, "description": skill.description})
            }
            "delete" => {
                let deleted = skills.delete(name)?;
                json!({"deleted": deleted})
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
                json!({"name": name, "path": path, "written": content.len()})
            }
            "delete_file" => {
                let path = arguments
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or("path is required for delete_file")?;
                skills.delete_file(name, path)?;
                json!({"name": name, "path": path, "deleted": true})
            }
            _ => {
                return Err(
                    "action must be create, update, delete, write_file or delete_file".into(),
                );
            }
        };
        hooks::emit_now(
            &self.context.db,
            self.context.config.clone(),
            &self.context.executor,
            &context.user_id,
            Some(&context.bot_id),
            &context.executor_scope(),
            "on_skill_lifecycle",
            json!({
                "action": action,
                "name": name,
                "path": arguments.get("path"),
                "result": result,
                "turn_id": context.turn_id,
                "session_id": context.conversation_id,
            }),
        )
        .await;
        Ok(result)
    }

    async fn manage_connections(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if arguments.get("mcp").and_then(Value::as_bool) == Some(false) {
            return Err("hosted connectors are not available in API mode; pass mcp=true".into());
        }
        match action {
            "status" => {
                let rows: Vec<(String, String, String, Option<String>, i64)> = sqlx::query_as(
                    "SELECT id, name, transport, url, enabled FROM mcp_servers WHERE user_id = ? ORDER BY created_at ASC",
                )
                .bind(&context.user_id)
                .fetch_all(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let tools = self.context.mcp.tools(&context.user_id).await;
                let connections: Vec<Value> = rows
                    .into_iter()
                    .map(|(id, name, transport, url, enabled)| {
                        let count = tools.iter().filter(|tool| tool.server_id == id).count();
                        json!({
                            "id": id,
                            "name": name,
                            "kind": "mcp",
                            "transport": transport,
                            "url": url,
                            "enabled": enabled != 0,
                            "tool_count": count,
                        })
                    })
                    .collect();
                Ok(json!({"connections": connections}))
            }
            "enable" => {
                let target = arguments
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("name is required for enable")?;
                let result = sqlx::query(
                    "UPDATE mcp_servers SET enabled = 1, updated_at = ? WHERE user_id = ? AND (id = ? OR name = ?)",
                )
                .bind(now_iso())
                .bind(&context.user_id)
                .bind(target)
                .bind(target)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                if result.rows_affected() == 0 {
                    return Err(format!("MCP connection not found: {target}"));
                }
                let tools = self
                    .context
                    .mcp
                    .refresh(&context.user_id)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(json!({"name": target, "enabled": true, "tools": tools.len()}))
            }
            other => Err(format!(
                "unsupported action '{other}'; use status or enable"
            )),
        }
    }

    async fn manage_catalog(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "search" => {
                let query = arguments
                    .get("query")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase();
                let kind = arguments
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("all");
                let mut entries = Vec::new();
                if kind == "all" || kind == "plugin" {
                    for plugin in crate::services::plugins::infos() {
                        let name = plugin
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let description = plugin
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if query.is_empty()
                            || name.to_ascii_lowercase().contains(&query)
                            || description.to_ascii_lowercase().contains(&query)
                        {
                            entries.push(json!({
                                "kind": "plugin",
                                "id": name,
                                "title": name,
                                "description": description,
                            }));
                        }
                    }
                }
                if kind == "all" || kind == "skill" {
                    let skills = SkillStore::new(
                        self.context.config.skills_dir_for_user(&context.user_id),
                    )
                    .list();
                    for skill in skills {
                        if query.is_empty()
                            || skill.name.to_ascii_lowercase().contains(&query)
                            || skill.description.to_ascii_lowercase().contains(&query)
                        {
                            entries.push(json!({
                                "kind": "skill",
                                "id": skill.name,
                                "title": skill.name,
                                "description": skill.description,
                            }));
                        }
                    }
                }
                entries.truncate(50);
                Ok(json!({"entries": entries, "query": query, "kind": kind}))
            }
            "install" => Err(
                "catalog install is unavailable in API mode. Add a JSON manifest to PLUGINS_DIR and restart, or create a skill with skill_manage.".into(),
            ),
            other => Err(format!("unsupported action '{other}'; use search")),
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

fn image_input(mime: String, data: Vec<u8>) -> ImageInput {
    ImageInput {
        mime,
        data_base64: STANDARD.encode(data),
    }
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

pub(crate) async fn resolve_public_addrs(
    url: &reqwest::Url,
    allow_private: bool,
    blocklist: &[String],
) -> Result<Vec<std::net::SocketAddr>, String> {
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
    let port = url
        .port_or_known_default()
        .ok_or("url has no usable port")?;
    let fail_private = || "private, loopback and link-local hosts are blocked".to_string();
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if !allow_private && is_private_ip(ip) {
            return Err(fail_private());
        }
        return Ok(vec![std::net::SocketAddr::new(ip, port)]);
    }
    let lower = host.to_ascii_lowercase();
    if !allow_private
        && (lower == "localhost"
            || lower.ends_with(".localhost")
            || lower == "metadata.google.internal")
    {
        return Err(fail_private());
    }
    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|_| "hostname could not be resolved".to_string())?
        .collect();
    if addrs.is_empty() {
        return Err("hostname could not be resolved".into());
    }
    if !allow_private && addrs.iter().any(|addr| is_private_ip(addr.ip())) {
        return Err(fail_private());
    }
    Ok(addrs)
}

/// Build a client pinned to the addresses that were just validated.
///
/// Validating a hostname and then letting it resolve again leaves a DNS
/// rebinding window between the check and the connection. `resolve_to_addrs`
/// makes the HTTP client use the checked addresses for this request.
pub(crate) async fn public_client(
    url: &reqwest::Url,
    allow_private: bool,
    blocklist: &[String],
    timeout: Duration,
) -> Result<reqwest::Client, String> {
    let addrs = resolve_public_addrs(url, allow_private, blocklist).await?;
    let host = url.host_str().ok_or("url has no host")?;
    let host = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    let mut builder = reqwest::Client::builder()
        .timeout(timeout)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none());
    if host.parse::<std::net::IpAddr>().is_err() {
        builder = builder.resolve_to_addrs(host, &addrs);
    }
    builder.build().map_err(|error| error.to_string())
}

pub(crate) async fn ensure_public_url(
    url: &reqwest::Url,
    allow_private: bool,
    blocklist: &[String],
) -> Result<(), String> {
    resolve_public_addrs(url, allow_private, blocklist)
        .await
        .map(|_| ())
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

#[derive(Clone)]
struct ExecuteCodeBridge {
    registry: ToolRegistry,
    context: ToolCallContext,
    token: String,
    calls: Arc<std::sync::atomic::AtomicUsize>,
    /// Paths successfully written by nested `write_file` / `patch` calls.
    /// Returned with the execute_code result so the runtime can trigger the
    /// `pre_verify` gate just as it does for direct edits.
    edited: Arc<std::sync::Mutex<Vec<String>>>,
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.bytes()
        .zip(right.bytes())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

/// Local RPC endpoint used by a running `execute_code` script. The server is
/// bound to loopback for the lifetime of one execution, so a token leak cannot
/// outlive the call. Only [`EXECUTE_CODE_TOOLS`] are reachable.
async fn execute_code_bridge(
    axum::extract::State(bridge): axum::extract::State<ExecuteCodeBridge>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> (axum::http::StatusCode, axum::Json<Value>) {
    use axum::http::StatusCode;

    let authorized = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|value| constant_time_eq(value, &bridge.token));
    if !authorized {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(json!({"error": "unauthorized"})),
        );
    }
    let request: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                axum::Json(json!({"error": "invalid JSON"})),
            );
        }
    };
    let name = request
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if !EXECUTE_CODE_TOOLS.contains(&name) {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({"error": format!("tool '{name}' is not available to execute_code")})),
        );
    }
    let arguments = request
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !arguments.is_object() {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"error": "arguments must be an object"})),
        );
    }
    if arguments.to_string().chars().count() > MAX_EXECUTE_CODE_TOOL_ARGS_CHARS {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            axum::Json(json!({"error": "arguments are too large"})),
        );
    }
    let mut arguments = arguments;
    // The top-level allowlist only contains execute_code, so nested calls must
    // be checked against the Bot's own tool allow/deny lists as well.
    let (allowed, disabled) = match super::runtime::tool_permissions(
        &bridge.registry.context.db,
        &bridge.context.user_id,
        &bridge.context.bot_id,
    )
    .await
    {
        Ok(permissions) => permissions,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                axum::Json(json!({"error": "failed to check tool permissions"})),
            );
        }
    };
    if !super::runtime::tool_permitted(name, &allowed, &disabled) {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({"error": format!("tool '{name}' is disabled for this bot")})),
        );
    }
    let hook_data = json!({
        "tool_name": name,
        "args": arguments,
        "turn_id": bridge.context.turn_id,
        "session_id": bridge.context.conversation_id,
        "source": "execute_code",
    });
    let pre = hooks::pre_tool_call(
        &bridge.registry.context.db,
        bridge.registry.context.config.clone(),
        &bridge.registry.context.executor,
        &bridge.context.user_id,
        Some(&bridge.context.bot_id),
        &bridge.context.executor_scope(),
        hook_data,
    )
    .await;
    if let Some(message) = pre.block {
        return (
            StatusCode::OK,
            axum::Json(json!({
                "result": {"error": "blocked by pre_tool_call hook", "message": message}
            })),
        );
    }
    arguments = pre.args;
    if !arguments.is_object()
        || arguments.to_string().chars().count() > MAX_EXECUTE_CODE_TOOL_ARGS_CHARS
    {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"error": "hook produced invalid arguments"})),
        );
    }
    let count = bridge
        .calls
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if count >= MAX_EXECUTE_CODE_TOOL_CALLS {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            axum::Json(json!({
                "error": format!("execute_code is limited to {MAX_EXECUTE_CODE_TOOL_CALLS} tool calls")
            })),
        );
    }
    if name == "shell" {
        if let Some(reason) = crate::agent::policy::hardline_violation(name, &arguments) {
            return (
                StatusCode::OK,
                axum::Json(json!({
                    "result": {"error": "blocked by hardline policy", "reason": reason}
                })),
            );
        }
        let patterns = crate::services::settings::raw_user_settings(
            &bridge.registry.context.db,
            &bridge.context.user_id,
        )
        .await
        .map(|settings| crate::services::settings::deny_commands(&settings))
        .unwrap_or_default();
        if let Some(reason) = crate::agent::policy::deny_list_violation(name, &arguments, &patterns)
        {
            return (
                StatusCode::OK,
                axum::Json(json!({
                    "result": {"error": "blocked by command denylist", "reason": reason}
                })),
            );
        }
        // There is no way to pause a running script for a human approval, so
        // any command that would normally be gated is refused instead of
        // being silently allowed.
        let (needs_approval, reason) = crate::agent::policy::requires_approval(
            name,
            &arguments,
            true,
            "dangerous",
            false,
            &[],
        );
        if needs_approval {
            return (
                StatusCode::OK,
                axum::Json(json!({
                    "result": {
                        "error": "blocked by execute_code command policy",
                        "reason": reason,
                        "message": "This command would require approval; call it as a top-level tool instead."
                    }
                })),
            );
        }
        if let Some(message) = hooks::pre_command(
            &bridge.registry.context.db,
            bridge.registry.context.config.clone(),
            &bridge.registry.context.executor,
            &bridge.context.user_id,
            Some(&bridge.context.bot_id),
            &bridge.context.executor_scope(),
            json!({
                "tool_name": "shell",
                "args": arguments,
                "command": arguments.get("command"),
                "cwd": arguments.get("cwd"),
                "turn_id": bridge.context.turn_id,
                "session_id": bridge.context.conversation_id,
                "source": "execute_code",
            }),
        )
        .await
        {
            return (
                StatusCode::OK,
                axum::Json(json!({
                    "result": {"error": "blocked by pre_command hook", "message": message}
                })),
            );
        }
    }
    let result = bridge
        .registry
        .execute_bridge_tool(name, &arguments, &bridge.context)
        .await;
    let is_error = serde_json::from_str::<Value>(&result)
        .map(|value| value.get("error").is_some())
        .unwrap_or(false);
    if !is_error && matches!(name, "write_file" | "patch") {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if let Some(path) = path {
            if let Ok(mut edited) = bridge.edited.lock() {
                if !edited.iter().any(|existing| existing == path) {
                    edited.push(path.to_string());
                }
            }
        }
    }
    let _ = audit::record_scoped(
        &bridge.registry.context.db,
        None,
        Some(&bridge.context.user_id),
        Some(&bridge.context.bot_id),
        "execute_code.tool_call",
        Some(&bridge.context.turn_id),
        json!({"tool": name, "status": if is_error { "error" } else { "ok" }}),
    )
    .await;
    let parsed = serde_json::from_str::<Value>(&result).unwrap_or(Value::String(result));
    (StatusCode::OK, axum::Json(json!({"result": parsed})))
}

const PYTHON_TOOL_PRELUDE: &str = r#"import json as _json
import os as _os
import sys as _sys
import types as _types
import urllib.error as _urlerror
import urllib.request as _urlrequest

_BRIDGE_URL = _os.environ.get("WENCY_TOOL_BRIDGE_URL", "").rstrip("/")
_BRIDGE_TOKEN = _os.environ.get("WENCY_TOOL_BRIDGE_TOKEN", "")

def call_tool(name, arguments=None, **kwargs):
    """Call an allowed agent tool and return its structured result."""
    if not _BRIDGE_URL:
        raise RuntimeError("execute_code tool bridge is not configured")
    args = dict(arguments or {})
    args.update(kwargs)
    body = _json.dumps({"name": name, "arguments": args}).encode("utf-8")
    request = _urlrequest.Request(
        _BRIDGE_URL + "/call",
        data=body,
        headers={
            "content-type": "application/json",
            "authorization": "Bearer " + _BRIDGE_TOKEN,
        },
        method="POST",
    )
    with _urlrequest.urlopen(request, timeout=295) as response:
        payload = _json.loads(response.read().decode("utf-8"))
    return payload.get("result", payload)

def read_file(path, offset=0, limit=20000):
    return call_tool("read_file", {"path": path, "offset": offset, "limit": limit})

def write_file(path, content):
    return call_tool("write_file", {"path": path, "content": content})

def patch(path, old, new):
    return call_tool("patch", {"path": path, "old": old, "new": new})

def list_dir(path="."):
    return call_tool("list_dir", {"path": path})

def grep(pattern, path=None, regex=False, glob=None, case_sensitive=True, max_results=100):
    args = {
        "pattern": pattern,
        "regex": regex,
        "case_sensitive": case_sensitive,
        "max_results": max_results,
    }
    if path is not None:
        args["path"] = path
    if glob is not None:
        args["glob"] = glob
    return call_tool("grep", args)

def glob(pattern, path=None, max_results=200):
    args = {"pattern": pattern, "max_results": max_results}
    if path is not None:
        args["path"] = path
    return call_tool("glob", args)

def web_search(query, count=5):
    return call_tool("web_search", {"query": query, "count": count})

def web_extract(url):
    return call_tool("web_extract", {"url": url})

def session_search(query, limit=10):
    return call_tool("session_search", {"query": query, "limit": limit})

def view_image(path=None, file_id=None):
    args = {}
    if path is not None:
        args["path"] = path
    if file_id is not None:
        args["file_id"] = file_id
    return call_tool("view_image", args)

def shell(command, cwd=None, timeout=60):
    args = {"command": command, "timeout": timeout}
    if cwd is not None:
        args["cwd"] = cwd
    return call_tool("shell", args)

wency_tools = _types.ModuleType("wency_tools")
for _export in (
    "call_tool",
    "read_file",
    "write_file",
    "patch",
    "list_dir",
    "grep",
    "glob",
    "web_search",
    "web_extract",
    "session_search",
    "view_image",
    "shell",
):
    setattr(wency_tools, _export, globals()[_export])
_sys.modules["wency_tools"] = wency_tools
"#;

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
