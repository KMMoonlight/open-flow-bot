from __future__ import annotations

from fastapi import Header, HTTPException, Request

from ..agent.loop import AgentRuntime
from ..db import Database, now_iso
from ..security import bearer_token, hash_token


def get_db(request: Request) -> Database:
    return request.app.state.db


def get_runtime(request: Request) -> AgentRuntime:
    return request.app.state.runtime


async def get_device(
    request: Request, authorization: str | None = Header(default=None)
) -> dict:
    token = bearer_token(authorization)
    if not token:
        raise HTTPException(status_code=401, detail="missing bearer token")
    db: Database = request.app.state.db
    row = await db.fetchone(
        "SELECT * FROM devices WHERE token_hash = ? AND revoked_at IS NULL",
        (hash_token(token),),
    )
    if row is None:
        raise HTTPException(status_code=401, detail="invalid or revoked device token")
    await db.execute(
        "UPDATE devices SET last_seen_at = ? WHERE id = ?", (now_iso(), row["id"])
    )
    return row


async def authenticate_ws_token(db: Database, token: str) -> dict | None:
    if not token:
        return None
    row = await db.fetchone(
        "SELECT * FROM devices WHERE token_hash = ? AND revoked_at IS NULL",
        (hash_token(token),),
    )
    if row is not None:
        await db.execute(
            "UPDATE devices SET last_seen_at = ? WHERE id = ?", (now_iso(), row["id"])
        )
    return row
