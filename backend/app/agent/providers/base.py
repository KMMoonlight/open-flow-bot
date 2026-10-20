from __future__ import annotations

from collections.abc import AsyncIterator
from dataclasses import dataclass, field
from typing import Any, Protocol


@dataclass
class ToolCall:
    id: str
    name: str
    arguments: dict[str, Any]
    raw_arguments: str = ""


@dataclass
class Message:
    role: str
    content: str = ""
    tool_calls: list[ToolCall] = field(default_factory=list)
    tool_call_id: str | None = None


@dataclass
class TextDelta:
    text: str


@dataclass
class ToolCalls:
    calls: list[ToolCall]


@dataclass
class Done:
    usage: dict[str, Any] = field(default_factory=dict)


StreamEvent = TextDelta | ToolCalls | Done


class Provider(Protocol):
    async def stream(
        self, messages: list[Message], tools: list[dict[str, Any]], model: str
    ) -> AsyncIterator[StreamEvent]: ...


class ProviderError(Exception):
    pass
