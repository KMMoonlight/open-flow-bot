from __future__ import annotations

import json
from typing import Annotated

from fastapi import APIRouter, Depends, HTTPException, Query, Request

from ..db import now_iso
from ..schemas import ConversationCreate
from ..security import new_id
from .deps import get_device

router = APIRouter(tags=["conversations"])


def serialize_message(row: dict) -> dict:
    calls = None
    if row.get("tool_calls_json"):
        try:
            calls = json.loads(row["tool_calls_json"])
        except json.JSONDecodeError:
            calls = None
    return {
        "seq": row["seq"],
        "id": row["id"],
        "conversation_id": row["conversation_id"],
        "turn_id": row["turn_id"],
        "role": row["role"],
        "content": row["content"],
        "tool_calls": calls,
        "tool_call_id": row["tool_call_id"],
        "created_at": row["created_at"],
    }


@router.get("/conversations")
async def list_conversations(
    request: Request, device: Annotated[dict, Depends(get_device)]
) -> list[dict]:
    db = request.app.state.db
    rows = await db.fetchall(
        """
        SELECT c.*,
               (SELECT m.content FROM messages m
                WHERE m.conversation_id = c.id AND m.role IN ('user', 'assistant')
                ORDER BY m.seq DESC LIMIT 1) AS last_message
        FROM conversations c
        WHERE c.archived_at IS NULL
        ORDER BY c.updated_at DESC
        LIMIT 100
        """
    )
    return [
        {
            "id": row["id"],
            "title": row["title"],
            "created_at": row["created_at"],
            "updated_at": row["updated_at"],
            "last_message": (row["last_message"] or "")[:200],
        }
        for row in rows
    ]


@router.post("/conversations", status_code=201)
async def create_conversation(
    request: Request,
    body: ConversationCreate,
    device: Annotated[dict, Depends(get_device)],
) -> dict:
    db = request.app.state.db
    conversation_id = new_id()
    created = now_iso()
    title = (body.title or "New conversation").strip()[:200]
    await db.execute(
        "INSERT INTO conversations(id, title, created_at, updated_at) VALUES(?, ?, ?, ?)",
        (conversation_id, title, created, created),
    )
    return {
        "id": conversation_id,
        "title": title,
        "created_at": created,
        "updated_at": created,
        "last_message": "",
    }


@router.get("/conversations/{conversation_id}")
async def get_conversation(
    request: Request,
    conversation_id: str,
    device: Annotated[dict, Depends(get_device)],
) -> dict:
    db = request.app.state.db
    row = await db.fetchone("SELECT * FROM conversations WHERE id = ?", (conversation_id,))
    if row is None:
        raise HTTPException(status_code=404, detail="conversation not found")
    return row


@router.get("/conversations/{conversation_id}/messages")
async def list_messages(
    request: Request,
    conversation_id: str,
    device: Annotated[dict, Depends(get_device)],
    after_seq: int = Query(default=0, ge=0),
    limit: int = Query(default=100, ge=1, le=200),
) -> dict:
    db = request.app.state.db
    conversation = await db.fetchone(
        "SELECT id FROM conversations WHERE id = ?", (conversation_id,)
    )
    if conversation is None:
        raise HTTPException(status_code=404, detail="conversation not found")
    rows = await db.fetchall(
        """
        SELECT * FROM messages
        WHERE conversation_id = ? AND seq > ?
        ORDER BY seq ASC
        LIMIT ?
        """,
        (conversation_id, after_seq, limit),
    )
    return {
        "messages": [serialize_message(row) for row in rows],
        "last_seq": rows[-1]["seq"] if rows else after_seq,
    }


@router.delete("/conversations/{conversation_id}", status_code=204)
async def archive_conversation(
    request: Request,
    conversation_id: str,
    device: Annotated[dict, Depends(get_device)],
) -> None:
    db = request.app.state.db
    row = await db.fetchone("SELECT id FROM conversations WHERE id = ?", (conversation_id,))
    if row is None:
        raise HTTPException(status_code=404, detail="conversation not found")
    await db.execute(
        "UPDATE conversations SET archived_at = ? WHERE id = ?",
        (now_iso(), conversation_id),
    )
