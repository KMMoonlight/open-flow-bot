from __future__ import annotations

import json
from collections.abc import Awaitable, Callable
from dataclasses import dataclass
from typing import Any

from . import builtin
from .builtin import ToolContext

Handler = Callable[[dict, ToolContext], Awaitable[str]]


@dataclass
class ToolSpec:
    name: str
    description: str
    parameters: dict[str, Any]
    handler: Handler


class ToolRegistry:
    def __init__(self) -> None:
        self._tools: dict[str, ToolSpec] = {}

    def register(self, spec: ToolSpec) -> None:
        self._tools[spec.name] = spec

    def names(self) -> list[str]:
        return sorted(self._tools)

    def schemas(self) -> list[dict[str, Any]]:
        return [
            {
                "type": "function",
                "function": {
                    "name": spec.name,
                    "description": spec.description,
                    "parameters": spec.parameters,
                },
            }
            for spec in self._tools.values()
        ]

    async def execute(self, name: str, arguments: dict[str, Any], ctx: ToolContext) -> str:
        spec = self._tools.get(name)
        if spec is None:
            return json.dumps({"error": f"unknown tool: {name}"}, ensure_ascii=False)
        try:
            result = await spec.handler(arguments, ctx)
        except Exception as exc:  # keep tool failures inside the conversation
            return json.dumps(
                {"error": f"{type(exc).__name__}: {exc}"}, ensure_ascii=False
            )
        if isinstance(result, str):
            return result
        return json.dumps(result, ensure_ascii=False)


def build_registry() -> ToolRegistry:
    registry = ToolRegistry()
    registry.register(
        ToolSpec(
            name="shell",
            description=(
                "Run a shell command inside the agent workspace. "
                "Use for inspecting files, running scripts and installing packages. "
                "Destructive commands require user approval."
            ),
            parameters={
                "type": "object",
                "properties": {
                    "command": {"type": "string", "description": "The command to run."},
                    "cwd": {
                        "type": "string",
                        "description": "Working directory, relative to /workspace.",
                    },
                    "timeout": {
                        "type": "integer",
                        "description": "Seconds before the process is killed (1-300).",
                    },
                },
                "required": ["command"],
                "additionalProperties": False,
            },
            handler=builtin.shell,
        )
    )
    registry.register(
        ToolSpec(
            name="read_file",
            description="Read a text file from the workspace. Returns numbered lines.",
            parameters={
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "offset": {"type": "integer", "description": "Line offset, 0-based."},
                    "limit": {"type": "integer", "description": "Max characters."},
                },
                "required": ["path"],
                "additionalProperties": False,
            },
            handler=builtin.read_file,
        )
    )
    registry.register(
        ToolSpec(
            name="write_file",
            description="Create or overwrite a file in the workspace.",
            parameters={
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "content": {"type": "string"},
                },
                "required": ["path", "content"],
                "additionalProperties": False,
            },
            handler=builtin.write_file,
        )
    )
    registry.register(
        ToolSpec(
            name="patch",
            description="Replace one exact substring in a workspace file.",
            parameters={
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "old": {"type": "string"},
                    "new": {"type": "string"},
                },
                "required": ["path", "old", "new"],
                "additionalProperties": False,
            },
            handler=builtin.patch,
        )
    )
    registry.register(
        ToolSpec(
            name="list_dir",
            description="List files and directories under a workspace path.",
            parameters={
                "type": "object",
                "properties": {"path": {"type": "string"}},
                "required": [],
                "additionalProperties": False,
            },
            handler=builtin.list_dir,
        )
    )
    registry.register(
        ToolSpec(
            name="web_search",
            description="Search the web through the configured SearXNG instance.",
            parameters={
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "count": {"type": "integer", "description": "1-10 results."},
                },
                "required": ["query"],
                "additionalProperties": False,
            },
            handler=builtin.web_search,
        )
    )
    registry.register(
        ToolSpec(
            name="web_extract",
            description="Fetch a public web page and return its readable text.",
            parameters={
                "type": "object",
                "properties": {"url": {"type": "string"}},
                "required": ["url"],
                "additionalProperties": False,
            },
            handler=builtin.web_extract,
        )
    )
    registry.register(
        ToolSpec(
            name="memory",
            description=(
                "Manage long-term memory entries. Use add for durable facts and preferences, "
                "list to inspect, remove to delete by substring."
            ),
            parameters={
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["add", "list", "remove"]},
                    "content": {"type": "string"},
                    "substring": {"type": "string"},
                },
                "required": ["action"],
                "additionalProperties": False,
            },
            handler=builtin.memory,
        )
    )
    return registry
