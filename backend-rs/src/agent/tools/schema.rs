use serde_json::{Value, json};

use crate::services::plugins;

use super::ToolRegistry;

impl ToolRegistry {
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
}
