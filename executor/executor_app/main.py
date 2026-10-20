from __future__ import annotations

from fastapi import Depends, FastAPI, Header, HTTPException
from pydantic import BaseModel, Field

from .config import settings
from .guard import GuardError, resolve_path
from .runner import run_command

app = FastAPI(title="Personal Agent Executor", version="0.1.0")


class ExecRequest(BaseModel):
    command: str = Field(min_length=1, max_length=20000)
    cwd: str | None = None
    timeout: int = Field(default=60, ge=1, le=300)


class ReadRequest(BaseModel):
    path: str
    offset: int = Field(default=0, ge=0)
    limit: int = Field(default=20000, ge=1, le=100000)


class WriteRequest(BaseModel):
    path: str
    content: str


class PatchRequest(BaseModel):
    path: str
    old: str = Field(min_length=1)
    new: str


def require_token(x_executor_token: str | None = Header(default=None)) -> None:
    if x_executor_token != settings.executor_token:
        raise HTTPException(status_code=401, detail="invalid executor token")


@app.get("/health")
async def health() -> dict:
    return {"status": "ok", "workspace": str(settings.workspace_dir)}


@app.post("/exec", dependencies=[Depends(require_token)])
async def exec_command(body: ExecRequest) -> dict:
    try:
        return await run_command(settings, body.command, body.cwd, body.timeout)
    except GuardError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc


@app.post("/read", dependencies=[Depends(require_token)])
async def read_file(body: ReadRequest) -> dict:
    try:
        path = resolve_path(settings, body.path, must_exist=True)
    except GuardError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    if not path.is_file():
        raise HTTPException(status_code=400, detail="not a file")
    try:
        text = path.read_text(encoding="utf-8", errors="replace")
    except OSError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    lines = text.splitlines(keepends=True)
    selected = lines[body.offset :]
    content = "".join(selected)
    truncated = len(content) > body.limit
    return {
        "path": str(path),
        "content": content[: body.limit],
        "truncated": truncated,
        "lines": len(lines),
    }


@app.post("/write", dependencies=[Depends(require_token)])
async def write_file(body: WriteRequest) -> dict:
    try:
        path = resolve_path(settings, body.path)
    except GuardError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    if path.is_dir():
        raise HTTPException(status_code=400, detail="path is a directory")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(body.content, encoding="utf-8")
    return {"path": str(path), "bytes": len(body.content.encode("utf-8"))}


@app.post("/patch", dependencies=[Depends(require_token)])
async def patch_file(body: PatchRequest) -> dict:
    try:
        path = resolve_path(settings, body.path, must_exist=True)
    except GuardError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    if not path.is_file():
        raise HTTPException(status_code=400, detail="not a file")
    text = path.read_text(encoding="utf-8")
    count = text.count(body.old)
    if count != 1:
        raise HTTPException(
            status_code=400,
            detail=f"expected exactly one match, found {count}",
        )
    path.write_text(text.replace(body.old, body.new, 1), encoding="utf-8")
    return {"path": str(path), "replaced": 1}


@app.post("/list", dependencies=[Depends(require_token)])
async def list_dir(body: ReadRequest) -> dict:
    try:
        path = resolve_path(settings, body.path, must_exist=True)
    except GuardError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    if not path.is_dir():
        raise HTTPException(status_code=400, detail="not a directory")
    entries = []
    for item in sorted(path.iterdir(), key=lambda p: (not p.is_dir(), p.name.lower()))[:500]:
        try:
            size = item.stat().st_size
        except OSError:
            size = 0
        entries.append(
            {
                "name": item.name,
                "type": "dir" if item.is_dir() else "file",
                "size": size,
            }
        )
    return {"path": str(path), "entries": entries}
