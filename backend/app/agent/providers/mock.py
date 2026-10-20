from __future__ import annotations

import asyncio
import json
import uuid
from collections.abc import AsyncIterator
from typing import Any

from .base import Done, Message, StreamEvent, TextDelta, ToolCall, ToolCalls


class MockProvider:
    """Deterministic provider for local development and tests.

    Commands:
      /shell <command>   -> emits a shell tool call
      /search <query>    -> emits a web_search tool call
      /echo <text>       -> streams the text back
      anything else      -> a short canned reply
    """

    async def stream(
        self, messages: list[Message], tools: list[dict[str, Any]], model: str
    ) -> AsyncIterator[StreamEvent]:
        last = messages[-1] if messages else Message(role="user", content="")
        if last.role == "tool":
            text = f"工具已执行完成。结果片段：{last.content[:300]}"
            async for event in self._text(text):
                yield event
            yield Done()
            return

        prompt = last.content.strip()
        if prompt.startswith("/shell "):
            call = ToolCall(
                id=f"call_{uuid.uuid4().hex[:12]}",
                name="shell",
                arguments={"command": prompt[len("/shell ") :].strip()},
                raw_arguments=json.dumps({"command": prompt[len("/shell ") :].strip()}),
            )
            yield ToolCalls([call])
            yield Done()
            return

        if prompt.startswith("/search "):
            query = prompt[len("/search ") :].strip()
            call = ToolCall(
                id=f"call_{uuid.uuid4().hex[:12]}",
                name="web_search",
                arguments={"query": query},
                raw_arguments=json.dumps({"query": query}),
            )
            yield ToolCalls([call])
            yield Done()
            return

        if prompt.startswith("/echo "):
            text = prompt[len("/echo ") :]
        elif prompt:
            text = (
                f"收到：{prompt[:400]}\n\n"
                "（这是 mock 模型。配置 OPENAI_API_KEY 并把 model_provider 设为 openai 后，"
                "这里会变成真实模型输出。）"
            )
        else:
            text = "你好，我是运行在你服务器上的 personal agent。"
        async for event in self._text(text):
            yield event
        yield Done()

    async def _text(self, text: str) -> AsyncIterator[StreamEvent]:
        # Chunk on character boundaries so the client can exercise streaming.
        for index in range(0, len(text), 8):
            await asyncio.sleep(0.005)
            yield TextDelta(text[index : index + 8])
