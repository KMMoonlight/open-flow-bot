from __future__ import annotations

import json
from collections.abc import AsyncIterator
from typing import Any

import httpx

from .base import (
    Done,
    Message,
    ProviderError,
    StreamEvent,
    TextDelta,
    ToolCall,
    ToolCalls,
)


class OpenAIProvider:
    """OpenAI-compatible /chat/completions streaming provider.

    Works with OpenAI, OpenRouter, vLLM, Ollama's OpenAI endpoint, etc.
    """

    def __init__(self, api_key: str, base_url: str, timeout: float = 120.0):
        self.api_key = api_key
        self.base_url = base_url.rstrip("/")
        self.timeout = timeout

    def _payload(self, messages: list[Message], tools: list[dict[str, Any]], model: str) -> dict:
        payload: dict[str, Any] = {
            "model": model,
            "messages": [self._message(message) for message in messages],
            "stream": True,
        }
        if tools:
            payload["tools"] = tools
            payload["tool_choice"] = "auto"
        return payload

    @staticmethod
    def _message(message: Message) -> dict[str, Any]:
        if message.role == "assistant" and message.tool_calls:
            return {
                "role": "assistant",
                "content": message.content or None,
                "tool_calls": [
                    {
                        "id": call.id,
                        "type": "function",
                        "function": {
                            "name": call.name,
                            "arguments": call.raw_arguments or json.dumps(call.arguments, ensure_ascii=False),
                        },
                    }
                    for call in message.tool_calls
                ],
            }
        if message.role == "tool":
            return {
                "role": "tool",
                "tool_call_id": message.tool_call_id or "",
                "content": message.content,
            }
        return {"role": message.role, "content": message.content}

    async def stream(
        self, messages: list[Message], tools: list[dict[str, Any]], model: str
    ) -> AsyncIterator[StreamEvent]:
        headers = {
            "Authorization": f"Bearer {self.api_key}",
            "Content-Type": "application/json",
        }
        url = f"{self.base_url}/chat/completions"
        buffers: dict[int, dict[str, str]] = {}
        usage: dict[str, Any] = {}

        async with httpx.AsyncClient(timeout=self.timeout) as client:
            async with client.stream(
                "POST", url, headers=headers, json=self._payload(messages, tools, model)
            ) as response:
                if response.status_code >= 400:
                    body = (await response.aread()).decode("utf-8", "replace")[:1000]
                    raise ProviderError(f"model provider returned {response.status_code}: {body}")
                async for line in response.aiter_lines():
                    if not line.startswith("data:"):
                        continue
                    data = line[5:].strip()
                    if not data or data == "[DONE]":
                        continue
                    try:
                        chunk = json.loads(data)
                    except json.JSONDecodeError:
                        continue
                    if chunk.get("usage"):
                        usage = chunk["usage"]
                    choices = chunk.get("choices") or []
                    if not choices:
                        continue
                    delta = choices[0].get("delta") or {}
                    text = delta.get("content")
                    if text:
                        yield TextDelta(text)
                    for tool_delta in delta.get("tool_calls") or []:
                        index = int(tool_delta.get("index", 0))
                        buffer = buffers.setdefault(
                            index, {"id": "", "name": "", "arguments": ""}
                        )
                        if tool_delta.get("id"):
                            buffer["id"] = tool_delta["id"]
                        function = tool_delta.get("function") or {}
                        if function.get("name"):
                            buffer["name"] += function["name"]
                        if function.get("arguments"):
                            buffer["arguments"] += function["arguments"]

        calls: list[ToolCall] = []
        for index in sorted(buffers):
            buffer = buffers[index]
            raw = buffer["arguments"] or "{}"
            try:
                arguments = json.loads(raw)
            except json.JSONDecodeError:
                arguments = {"_raw": raw}
            calls.append(
                ToolCall(
                    id=buffer["id"] or f"call_{index}",
                    name=buffer["name"],
                    arguments=arguments,
                    raw_arguments=raw,
                )
            )
        if calls:
            yield ToolCalls(calls)
        yield Done(usage=usage)
