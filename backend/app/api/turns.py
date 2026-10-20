from __future__ import annotations

import asyncio
from typing import Annotated

from fastapi import APIRouter, Depends, HTTPException, Request

from ..db import now_iso
from ..schemas import TurnCreate
from ..security import new_id
from .deps import get_device, get_runtime

router = APIRouter(tags=["turns"])


def turn_payload(row: dict) -> dict:
    return {
        "id": row["id"],
        "conversation_id": row["conversation_id"],
        "status": row["status"],
        "error": row["error"],
        "created_at": row["created_at"],
        "started_at": row["started_at"],
        "finished_at": row["finished_at"],
    }


@router.post("/conversations/{conversation_id}/turns", status_code=202)
async def create_turn(
    request: Request,
    conversation_id: str,
    body: TurnCreate,
    device: Annotated[dict, Depends(get_device)],
) -> dict:
    db = request.app.state.db
    runtime = get_runtime(request)
    conversation = await db.fetchone(
        "SELECT * FROM conversations WHERE id = ?", (conversation_id,)
    )
    if conversation is None:
        raise HTTPException(status_code=404, detail="conversation not found")

    existing = await db.fetchone(
        "SELECT * FROM turns WHERE conversation_id = ? AND client_msg_id = ?",
        (conversation_id, body.client_msg_id),
    )
    if existing is not None:
        return turn_payload(existing)

    turn_id = new_id()
    created = now_iso()
    await db.execute(
        """
        INSERT INTO turns(id, conversation_id, status, client_msg_id, created_at)
        VALUES(?, ?, 'queued', ?, ?)
        """,
        (turn_id, conversation_id, body.client_msg_id, created),
    )
    turn = await db.fetchone("SELECT * FROM turns WHERE id = ?", (turn_id,))
    assert turn is not None
    await runtime.append_user_message(turn, body.text)

    if conversation["title"] in ("", "New conversation", "New Conversation"):
        title = body.text.strip().splitlines()[0][:60] or "New conversation"
        await db.execute(
            "UPDATE conversations SET title = ?, updated_at = ? WHERE id = ?",
            (title, created, conversation_id),
        )

    if request.app.state.settings.turn_inline:
        await runtime.start_turn(turn_id)
    else:
        asyncio.create_task(runtime.start_turn(turn_id))

    fresh = await db.fetchone("SELECT * FROM turns WHERE id = ?", (turn_id,))
    assert fresh is not None
    return turn_payload(fresh)


@router.get("/turns/{turn_id}")
async def get_turn(
    request: Request,
    turn_id: str,
    device: Annotated[dict, Depends(get_device)],
) -> dict:
    db = request.app.state.db
    row = await db.fetchone("SELECT * FROM turns WHERE id = ?", (turn_id,))
    if row is None:
        raise HTTPException(status_code=404, detail="turn not found")
    return turn_payload(row)


@router.post("/turns/{turn_id}/cancel")
async def cancel_turn(
    request: Request,
    turn_id: str,
    device: Annotated[dict, Depends(get_device)],
) -> dict:
    runtime = get_runtime(request)
    row = await runtime.cancel_turn(turn_id)
    if row is None:
        raise HTTPException(status_code=404, detail="turn not found")
    return turn_payload(row)
