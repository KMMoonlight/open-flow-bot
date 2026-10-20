from __future__ import annotations

from typing import Any

import httpx


class ToolError(Exception):
    pass


class ExecutorClient:
    """Thin client for the isolated executor service."""

    def __init__(self, base_url: str, token: str, timeout: float = 120.0):
        self.base_url = base_url.rstrip("/")
        self.token = token
        self.timeout = timeout

    async def _post(self, path: str, payload: dict[str, Any]) -> dict[str, Any]:
        try:
            async with httpx.AsyncClient(timeout=self.timeout) as client:
                response = await client.post(
                    f"{self.base_url}{path}",
                    json=payload,
                    headers={"X-Executor-Token": self.token},
                )
        except httpx.HTTPError as exc:
            raise ToolError(f"executor is unreachable: {exc}") from exc
        if response.status_code >= 400:
            detail = response.text[:500]
            raise ToolError(f"executor returned {response.status_code}: {detail}")
        return response.json()

    async def exec(self, command: str, cwd: str | None = None, timeout: int = 60) -> dict:
        return await self._post("/exec", {"command": command, "cwd": cwd, "timeout": timeout})

    async def read(self, path: str, offset: int = 0, limit: int = 20000) -> dict:
        return await self._post("/read", {"path": path, "offset": offset, "limit": limit})

    async def write(self, path: str, content: str) -> dict:
        return await self._post("/write", {"path": path, "content": content})

    async def patch(self, path: str, old: str, new: str) -> dict:
        return await self._post("/patch", {"path": path, "old": old, "new": new})

    async def list(self, path: str = ".") -> dict:
        return await self._post("/list", {"path": path})

    async def health(self) -> bool:
        try:
            async with httpx.AsyncClient(timeout=5.0) as client:
                response = await client.get(f"{self.base_url}/health")
            return response.status_code == 200
        except httpx.HTTPError:
            return False
