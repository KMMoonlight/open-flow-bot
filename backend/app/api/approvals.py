from __future__ import annotations

import asyncio
import json
from typing import Annotated

from fastapi import APIRouter, Depends, HTTPException, Query, Request

from ..db import now_iso, record_event
from ..schemas import DecisionRequest
from .deps import get_device, get_runtime

router = APIRouter(tags=["approvals"])


def serialize_approval(row: dict) -> dict:
    try:
        action = json.loads(row["action_json"])
    except json.JSONDecodeError:
        action = {}
    return {
        "id": row["id"],
        "turn_id": row["turn_id"],
        "tool_call_id": row["tool_call_id"],
        "tool": row["tool_name"],
        "action": action,
        "reason": row["reason"],
        "status": row["status"],
        "decision": row["decision"],
        "expires_at": row["expires_at"],
        "created_at": row["created_at"],
        "decided_at": row["decided_at"],
    }


async def expire_pending(db) -> None:
    await db.execute(
        "UPDATE approvals SET status = 'expired' WHERE status = 'pending' AND expires_at < ?",
        (now_iso(),),
    )


@router.get("/approvals")
async def list_approvals(
    request: Request,
    device: Annotated[dict, Depends(get_device)],
    status: str = Query(default="pending"),
) -> list[dict]:
    db = request.app.state.db
    await expire_pending(db)
    if status == "all":
        rows = await db.fetchall(
            "SELECT * FROM approvals ORDER BY created_at DESC LIMIT 100"
        )
    else:
        rows = await db.fetchall(
            "SELECT * FROM approvals WHERE status = ? ORDER BY created_at DESC LIMIT 100",
            (status,),
        )
    return [serialize_approval(row) for row in rows]


@router.post("/approvals/{approval_id}/decision")
async def decide(
    request: Request,
    approval_id: str,
    body: DecisionRequest,
    device: Annotated[dict, Depends(get_device)],
) -> dict:
    db = request.app.state.db
    runtime = get_runtime(request)
    await expire_pending(db)
    row = await db.fetchone("SELECT * FROM approvals WHERE id = ?", (approval_id,))
    if row is None:
        raise HTTPException(status_code=404, detail="approval not found")
    if row["status"] != "pending":
        raise HTTPException(
            status_code=409, detail=f"approval is already {row['status']}"
        )

    status = "denied" if body.decision == "deny" else "allowed"
    await db.execute(
        """
        UPDATE approvals
        SET status = ?, decision = ?, decided_at = ?
        WHERE id = ? AND status = 'pending'
        """,
        (status, body.decision, now_iso(), approval_id),
    )

    if body.decision == "allow_always" and row["tool_name"] == "shell":
        try:
            command = json.loads(row["action_json"]).get("command", "").strip()
        except json.JSONDecodeError:
            command = ""
        if command:
            current = await db.fetchone(
                "SELECT value FROM settings WHERE key = 'always_allow_commands'"
            )
            try:
                values = json.loads(current["value"]) if current else []
            except json.JSONDecodeError:
                values = []
            if command not in values:
                values.append(command)
            await db.execute(
                """
                INSERT INTO settings(key, value) VALUES('always_allow_commands', ?)
                ON CONFLICT(key) DO UPDATE SET value = excluded.value
                """,
                (json.dumps(values, ensure_ascii=False),),
            )

    await db.execute(
        """
        INSERT INTO audit_log(device_id, action, target, detail_json, created_at)
        VALUES(?, 'approval.decided', ?, ?, ?)
        """,
        (device["id"], approval_id, json.dumps({"decision": body.decision}), now_iso()),
    )

    turn = await db.fetchone("SELECT * FROM turns WHERE id = ?", (row["turn_id"],))
    if turn is not None:
        event = await record_event(
            db,
            "approval.decided",
            conversation_id=turn["conversation_id"],
            turn_id=turn["id"],
            payload={
                "approval_id": approval_id,
                "decision": body.decision,
                "status": status,
            },
        )
        await request.app.state.bus.publish(
            {
                "type": "event",
                "seq": event["seq"],
                "event": event["type"],
                "conversation_id": event["conversation_id"],
                "turn_id": event["turn_id"],
                "message_seq": event["message_seq"],
                "payload": event["payload"],
                "ts": event["created_at"],
            }
        )
        if request.app.state.settings.turn_inline:
            await runtime.maybe_resume(turn["id"])
        else:
            asyncio.create_task(runtime.maybe_resume(turn["id"]))

    fresh = await db.fetchone("SELECT * FROM approvals WHERE id = ?", (approval_id,))
    assert fresh is not None
    return serialize_approval(fresh)
