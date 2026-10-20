from __future__ import annotations

from typing import Annotated

from fastapi import APIRouter, Depends, Query, Request

from ..db import now_iso
from .approvals import expire_pending, serialize_approval
from .conversations import serialize_message
from .deps import get_device

router = APIRouter(tags=["sync"])


def chunks(items: list, size: int = 400):
    for index in range(0, len(items), size):
        yield items[index : index + size]


@router.get("/sync")
async def sync(
    request: Request,
    device: Annotated[dict, Depends(get_device)],
    since_seq: int = Query(default=0, ge=0),
    limit: int = Query(default=500, ge=1, le=1000),
) -> dict:
    db = request.app.state.db
    await expire_pending(db)

    events = await db.fetchall(
        "SELECT * FROM events WHERE id > ? ORDER BY id ASC LIMIT ?",
        (since_seq, limit),
    )
    message_seqs = sorted(
        {
            event["message_seq"]
            for event in events
            if event["message_seq"] is not None
        }
    )
    conversation_ids = sorted(
        {event["conversation_id"] for event in events if event["conversation_id"]}
    )
    turn_ids = sorted({event["turn_id"] for event in events if event["turn_id"]})

    messages: list[dict] = []
    for group in chunks(message_seqs):
        placeholders = ",".join("?" for _ in group)
        rows = await db.fetchall(
            f"SELECT * FROM messages WHERE seq IN ({placeholders}) ORDER BY seq ASC",
            tuple(group),
        )
        messages.extend(serialize_message(row) for row in rows)

    conversations: list[dict] = []
    if since_seq == 0:
        rows = await db.fetchall(
            "SELECT * FROM conversations WHERE archived_at IS NULL ORDER BY updated_at DESC LIMIT 100"
        )
        conversations = [dict(row) for row in rows]
    elif conversation_ids:
        for group in chunks(conversation_ids):
            placeholders = ",".join("?" for _ in group)
            rows = await db.fetchall(
                f"SELECT * FROM conversations WHERE id IN ({placeholders})",
                tuple(group),
            )
            conversations.extend(dict(row) for row in rows)

    turns: list[dict] = []
    for group in chunks(turn_ids):
        placeholders = ",".join("?" for _ in group)
        rows = await db.fetchall(
            f"SELECT * FROM turns WHERE id IN ({placeholders})", tuple(group)
        )
        turns.extend(
            {
                "id": row["id"],
                "conversation_id": row["conversation_id"],
                "status": row["status"],
                "error": row["error"],
                "created_at": row["created_at"],
                "started_at": row["started_at"],
                "finished_at": row["finished_at"],
            }
            for row in rows
        )

    approvals = await db.fetchall(
        "SELECT * FROM approvals WHERE status = 'pending' ORDER BY created_at DESC"
    )
    settings_rows = await db.fetchall("SELECT key, value FROM settings")
    max_row = await db.fetchone("SELECT COALESCE(MAX(id), 0) AS max_id FROM events")

    return {
        "server_version": request.app.state.version,
        "server_time": now_iso(),
        "last_seq": max_row["max_id"] if max_row else since_seq,
        "has_more": len(events) >= limit,
        "conversations": conversations,
        "messages": messages,
        "turns": turns,
        "approvals": [serialize_approval(row) for row in approvals],
        "settings": {row["key"]: row["value"] for row in settings_rows},
    }
