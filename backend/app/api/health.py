from __future__ import annotations

from fastapi import APIRouter, Request

router = APIRouter(tags=["health"])


@router.get("/health")
async def health(request: Request) -> dict:
    db = request.app.state.db
    database_ok = await db.ping()
    executor_ok = await request.app.state.executor.health()
    return {
        "status": "ok" if database_ok and executor_ok else "degraded",
        "version": request.app.state.version,
        "database": database_ok,
        "executor": executor_ok,
    }
