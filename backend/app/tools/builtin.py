from __future__ import annotations

import ipaddress
import json
import re
import socket
from dataclasses import dataclass
from html.parser import HTMLParser
from typing import Any
from urllib.parse import urljoin, urlparse

import httpx

from ..config import Settings
from ..services.memory import MemoryError, MemoryStore
from .executor_client import ExecutorClient, ToolError


@dataclass
class ToolContext:
    settings: Settings
    executor: ExecutorClient
    memory: MemoryStore


def ok(**values: Any) -> str:
    return json.dumps(values, ensure_ascii=False)


def error(message: str) -> str:
    return json.dumps({"error": message}, ensure_ascii=False)


class _TextExtractor(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self.parts: list[str] = []
        self.skip = 0
        self.title = ""
        self._in_title = False

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        if tag in ("script", "style", "noscript", "svg"):
            self.skip += 1
        elif tag == "title":
            self._in_title = True

    def handle_endtag(self, tag: str) -> None:
        if tag in ("script", "style", "noscript", "svg") and self.skip:
            self.skip -= 1
        elif tag == "title":
            self._in_title = False

    def handle_data(self, data: str) -> None:
        text = data.strip()
        if not text:
            return
        if self._in_title:
            self.title = f"{self.title} {text}".strip()
        elif not self.skip:
            self.parts.append(text)


def _is_private_address(address: ipaddress.IPv4Address | ipaddress.IPv6Address) -> bool:
    return (
        address.is_private
        or address.is_loopback
        or address.is_link_local
        or address.is_reserved
        or address.is_multicast
        or address.is_unspecified
    )


def _is_private_host(host: str) -> bool:
    if not host:
        return True
    if host in ("localhost", "metadata.google.internal"):
        return True
    try:
        return _is_private_address(ipaddress.ip_address(host))
    except ValueError:
        pass
    try:
        infos = socket.getaddrinfo(host, None)
    except socket.gaierror:
        return True
    for info in infos:
        try:
            if _is_private_address(ipaddress.ip_address(info[4][0])):
                return True
        except ValueError:
            return True
    return False


async def shell(arguments: dict, ctx: ToolContext) -> str:
    command = str(arguments.get("command", "")).strip()
    if not command:
        return error("command is required")
    timeout = int(arguments.get("timeout") or 60)
    timeout = max(1, min(timeout, 300))
    cwd = arguments.get("cwd") or None
    try:
        result = await ctx.executor.exec(command, cwd=cwd, timeout=timeout)
    except ToolError as exc:
        return error(str(exc))
    return ok(
        exit_code=result.get("exit_code"),
        stdout=(result.get("stdout") or "")[:20000],
        stderr=(result.get("stderr") or "")[:8000],
    )


async def read_file(arguments: dict, ctx: ToolContext) -> str:
    path = str(arguments.get("path", "")).strip()
    if not path:
        return error("path is required")
    offset = max(0, int(arguments.get("offset") or 0))
    limit = max(1, min(int(arguments.get("limit") or 20000), 100000))
    try:
        result = await ctx.executor.read(path, offset=offset, limit=limit)
    except ToolError as exc:
        return error(str(exc))
    return ok(path=result.get("path"), content=result.get("content"), truncated=result.get("truncated"))


async def write_file(arguments: dict, ctx: ToolContext) -> str:
    path = str(arguments.get("path", "")).strip()
    content = arguments.get("content")
    if not path or not isinstance(content, str):
        return error("path and content are required")
    if len(content) > 500_000:
        return error("content is too large (max 500000 chars)")
    try:
        result = await ctx.executor.write(path, content)
    except ToolError as exc:
        return error(str(exc))
    return ok(path=result.get("path"), bytes=result.get("bytes"))


async def patch(arguments: dict, ctx: ToolContext) -> str:
    path = str(arguments.get("path", "")).strip()
    old = arguments.get("old")
    new = arguments.get("new")
    if not path or not isinstance(old, str) or not isinstance(new, str):
        return error("path, old and new are required")
    try:
        result = await ctx.executor.patch(path, old, new)
    except ToolError as exc:
        return error(str(exc))
    return ok(path=result.get("path"), replaced=result.get("replaced"))


async def list_dir(arguments: dict, ctx: ToolContext) -> str:
    path = str(arguments.get("path") or ".").strip()
    try:
        result = await ctx.executor.list(path)
    except ToolError as exc:
        return error(str(exc))
    return ok(path=result.get("path"), entries=result.get("entries"))


async def web_search(arguments: dict, ctx: ToolContext) -> str:
    query = str(arguments.get("query", "")).strip()
    if not query:
        return error("query is required")
    if not ctx.settings.searxng_url:
        return error("web_search is not configured; set SEARXNG_URL to a SearXNG instance")
    count = max(1, min(int(arguments.get("count") or 5), 10))
    try:
        async with httpx.AsyncClient(timeout=20.0) as client:
            response = await client.get(
                f"{ctx.settings.searxng_url.rstrip('/')}/search",
                params={"q": query, "format": "json"},
            )
            response.raise_for_status()
            data = response.json()
    except Exception as exc:
        return error(f"web_search failed: {exc}")
    results = []
    for item in (data.get("results") or [])[:count]:
        results.append(
            {
                "title": item.get("title", ""),
                "url": item.get("url", ""),
                "snippet": (item.get("content") or "")[:500],
            }
        )
    return ok(query=query, results=results)


async def web_extract(arguments: dict, ctx: ToolContext) -> str:
    url = str(arguments.get("url", "")).strip()
    try:
        async with httpx.AsyncClient(
            timeout=20.0,
            follow_redirects=False,
            headers={"User-Agent": "personal-agent/0.1"},
        ) as client:
            response = None
            for _ in range(4):
                parsed = urlparse(url)
                if parsed.scheme not in ("http", "https") or not parsed.hostname:
                    return error("url must be http(s)")
                if _is_private_host(parsed.hostname):
                    return error("private, loopback and link-local hosts are blocked")
                response = await client.get(url)
                if response.status_code in (301, 302, 303, 307, 308):
                    location = response.headers.get("location")
                    if not location:
                        break
                    url = urljoin(url, location)
                    continue
                break
            if response is None:
                return error("web_extract failed: no response")
            response.raise_for_status()
    except Exception as exc:
        return error(f"web_extract failed: {exc}")
    final_host = urlparse(str(response.url)).hostname or ""
    if _is_private_host(final_host):
        return error("redirected to a private address")
    if len(response.content) > 2_000_000:
        return error("page is larger than 2MB")
    content_type = response.headers.get("content-type", "")
    if "text/html" not in content_type and "text/plain" not in content_type:
        return error(f"unsupported content type: {content_type}")
    if "text/plain" in content_type:
        return ok(url=str(response.url), title="", text=response.text[:20000])
    extractor = _TextExtractor()
    extractor.feed(response.text)
    text = re.sub(r"\n{3,}", "\n\n", "\n".join(extractor.parts))
    return ok(url=str(response.url), title=extractor.title, text=text[:20000])


async def memory(arguments: dict, ctx: ToolContext) -> str:
    action = str(arguments.get("action", "")).strip()
    try:
        if action == "add":
            entry = ctx.memory.add(str(arguments.get("content", "")))
            return ok(added=entry, total_chars=len(ctx.memory.read()))
        if action == "list":
            return ok(entries=ctx.memory.entries(), total_chars=len(ctx.memory.read()))
        if action == "remove":
            removed = ctx.memory.remove(str(arguments.get("substring", "")))
            return ok(removed=removed)
    except MemoryError as exc:
        return error(str(exc))
    return error("action must be add, list or remove")
