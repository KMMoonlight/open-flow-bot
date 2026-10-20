from __future__ import annotations

import threading
from pathlib import Path

SEPARATOR = "\n§\n"


class MemoryError(Exception):
    pass


class MemoryStore:
    """A bounded, human-editable memory file.

    The agent sees the whole file in the system prompt (via read()), and mutates it
    through this store. The limit forces curation instead of unbounded growth.
    """

    def __init__(self, path: Path, limit: int = 2200):
        self.path = path
        self.limit = limit
        self._lock = threading.Lock()

    def read(self) -> str:
        if not self.path.exists():
            return ""
        return self.path.read_text(encoding="utf-8").strip()

    def entries(self) -> list[str]:
        raw = self.read()
        if not raw:
            return []
        return [part.strip() for part in raw.split(SEPARATOR) if part.strip()]

    def add(self, content: str) -> str:
        content = content.strip()
        if not content:
            raise MemoryError("memory entry is empty")
        with self._lock:
            current = self.read()
            if content in self.entries():
                raise MemoryError("memory entry already exists")
            candidate = f"{current}{SEPARATOR}{content}" if current else content
            if len(candidate) > self.limit:
                raise MemoryError(
                    f"memory is full ({len(candidate)}/{self.limit} chars); "
                    "remove or shorten an entry first"
                )
            self.path.parent.mkdir(parents=True, exist_ok=True)
            self.path.write_text(candidate, encoding="utf-8")
        return content

    def remove(self, substring: str) -> int:
        substring = substring.strip()
        if not substring:
            raise MemoryError("substring is empty")
        with self._lock:
            entries = self.entries()
            kept = [entry for entry in entries if substring not in entry]
            removed = len(entries) - len(kept)
            if removed == 0:
                return 0
            self.path.write_text(SEPARATOR.join(kept), encoding="utf-8")
            return removed
