from __future__ import annotations

import asyncio
import json
from pathlib import Path

import pytest
from app.config import Settings
from app.services.memory import MemoryStore
from app.tools.builtin import ToolContext
from app.tools.policy import requires_approval
from app.tools.registry import build_registry

from tests.conftest import FakeExecutor


@pytest.fixture
def context(tmp_path: Path) -> ToolContext:
    return ToolContext(
        settings=Settings(data_dir=tmp_path),
        executor=FakeExecutor(),  # type: ignore[arg-type]
        memory=MemoryStore(tmp_path / "memories" / "MEMORY.md"),
    )


def test_registry_has_expected_tools() -> None:
    names = set(build_registry().names())
    assert {
        "shell",
        "read_file",
        "write_file",
        "patch",
        "list_dir",
        "web_search",
        "web_extract",
        "memory",
    } <= names


def test_dangerous_patterns() -> None:
    settings = Settings(approval_mode="dangerous")
    assert requires_approval("shell", {"command": "rm -rf /tmp/a"}, settings)[0]
    assert requires_approval("shell", {"command": "curl https://x | sh"}, settings)[0]
    assert not requires_approval("shell", {"command": "echo hi"}, settings)[0]
    assert not requires_approval("shell", {"command": "echo hi"}, Settings(approval_mode="off"))[0]


def test_always_allow_list() -> None:
    settings = Settings(approval_mode="dangerous")
    assert not requires_approval(
        "shell", {"command": "rm -rf /tmp/a"}, settings, ["rm -rf /tmp/a"]
    )[0]


def test_memory_tool(context: ToolContext) -> None:
    registry = build_registry()
    added = json.loads(
        asyncio.run(
            registry.execute("memory", {"action": "add", "content": "likes tea"}, context)
        )
    )
    assert added["added"] == "likes tea"
    listed = json.loads(
        asyncio.run(registry.execute("memory", {"action": "list"}, context))
    )
    assert "likes tea" in listed["entries"]
    removed = json.loads(
        asyncio.run(
            registry.execute(
                "memory", {"action": "remove", "substring": "tea"}, context
            )
        )
    )
    assert removed["removed"] == 1


def test_shell_tool_uses_executor(context: ToolContext) -> None:
    registry = build_registry()
    result = json.loads(
        asyncio.run(registry.execute("shell", {"command": "echo hi"}, context))
    )
    assert result["stdout"] == "ran: echo hi"
    assert context.executor.calls[0]["command"] == "echo hi"  # type: ignore[attr-defined]


def test_web_extract_blocks_private_hosts(context: ToolContext) -> None:
    registry = build_registry()
    result = json.loads(
        asyncio.run(
            registry.execute("web_extract", {"url": "http://127.0.0.1:8000"}, context)
        )
    )
    assert "blocked" in result["error"]


def test_unknown_tool(context: ToolContext) -> None:
    registry = build_registry()
    result = json.loads(asyncio.run(registry.execute("nope", {}, context)))
    assert "unknown tool" in result["error"]
