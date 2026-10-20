from __future__ import annotations

import asyncio
import json
from typing import Any

from fastapi import APIRouter, WebSocket, WebSocketDisconnect

from .deps import authenticate_ws_token

router = APIRouter()


def frame(event: dict[str, Any]) -> dict[str, Any]:
    return {
        "type": "event",
        "seq": event["seq"],
        "event": event["type"],
        "conversation_id": event["conversation_id"],
        "turn_id": event["turn_id"],
        "message_seq": event["message_seq"],
        "payload": event["payload"],
        "ts": event["created_at"],
    }


def frame_row(row: dict[str, Any]) -> dict[str, Any]:
    try:
        payload = json.loads(row["payload_json"])
    except (json.JSONDecodeError, TypeError):
        payload = {}
    return {
        "type": "event",
        "seq": row["id"],
        "event": row["type"],
        "conversation_id": row["conversation_id"],
        "turn_id": row["turn_id"],
        "message_seq": row["message_seq"],
        "payload": payload,
        "ts": row["created_at"],
    }


@router.websocket("/stream")
async def stream(websocket: WebSocket) -> None:
    await websocket.accept()
    db = websocket.app.state.db
    bus = websocket.app.state.bus

    try:
        hello = await asyncio.wait_for(websocket.receive_json(), timeout=10)
    except (TimeoutError, WebSocketDisconnect, json.JSONDecodeError):
        await websocket.close(code=4401)
        return
    if not isinstance(hello, dict) or hello.get("type") != "hello":
        await websocket.close(code=4401)
        return
    device = await authenticate_ws_token(db, str(hello.get("token", "")))
    if device is None:
        await websocket.close(code=4401)
        return

    try:
        since_seq = max(0, int(hello.get("since_seq") or 0))
    except (TypeError, ValueError):
        since_seq = 0
    queue = bus.subscribe()
    last_sent = since_seq
    try:
        max_row = await db.fetchone("SELECT COALESCE(MAX(id), 0) AS max_id FROM events")
        await websocket.send_json(
            {
                "type": "hello",
                "device_id": device["id"],
                "server_seq": max_row["max_id"] if max_row else 0,
            }
        )

        replay = await db.fetchall(
            "SELECT * FROM events WHERE id > ? ORDER BY id ASC LIMIT 200",
            (since_seq,),
        )
        for event in replay:
            await websocket.send_json(frame_row(event))
            last_sent = max(last_sent, int(event["id"]))

        while True:
            try:
                event = await asyncio.wait_for(queue.get(), timeout=20)
            except TimeoutError:
                current = await db.fetchone(
                    "SELECT revoked_at FROM devices WHERE id = ?", (device["id"],)
                )
                if current is None or current["revoked_at"]:
                    await websocket.close(code=4401)
                    return
                await websocket.send_json({"type": "ping"})
                continue
            seq = int(event.get("seq") or 0)
            if seq and seq <= last_sent:
                continue
            await websocket.send_json(event)
            if seq:
                last_sent = seq
    except WebSocketDisconnect:
        pass
    except RuntimeError:
        pass
    finally:
        bus.unsubscribe(queue)
