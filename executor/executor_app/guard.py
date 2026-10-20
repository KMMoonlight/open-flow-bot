from __future__ import annotations

from pathlib import Path

from .config import Settings


class GuardError(Exception):
    pass


def resolve_path(
    settings: Settings,
    raw: str,
    *,
    allow_files: bool = True,
    must_exist: bool = False,
) -> Path:
    raw = (raw or ".").strip()
    candidate = Path(raw)
    if not candidate.is_absolute():
        candidate = settings.workspace_dir / candidate
    resolved = candidate.resolve(strict=False)

    roots = [settings.workspace_dir.resolve()]
    if allow_files:
        roots.append(settings.files_dir.resolve())
    if not any(resolved == root or resolved.is_relative_to(root) for root in roots):
        raise GuardError("path escapes /workspace and /files")
    if must_exist and not resolved.exists():
        raise GuardError("path does not exist")
    return resolved
