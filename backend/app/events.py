from __future__ import annotations

import asyncio
from typing import Any


class EventBus:
    """In-process fan-out for WebSocket clients.

    Single-user, single-process by design. Events are also written to SQLite so a
    client that was disconnected can recover through /v1/sync.
    """

    def __init__(self) -> None:
        self._subscribers: set[asyncio.Queue[dict[str, Any]]] = set()

    def subscribe(self) -> asyncio.Queue[dict[str, Any]]:
        queue: asyncio.Queue[dict[str, Any]] = asyncio.Queue(maxsize=1000)
        self._subscribers.add(queue)
        return queue

    def unsubscribe(self, queue: asyncio.Queue[dict[str, Any]]) -> None:
        self._subscribers.discard(queue)

    async def publish(self, event: dict[str, Any]) -> None:
        for queue in list(self._subscribers):
            try:
                queue.put_nowait(event)
            except asyncio.QueueFull:
                # A slow client is not allowed to block a turn. It will recover via sync.
                pass

    @property
    def subscriber_count(self) -> int:
        return len(self._subscribers)
