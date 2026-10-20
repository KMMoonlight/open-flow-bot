from __future__ import annotations

import time
from collections import deque
from typing import Annotated

from fastapi import APIRouter, Depends, HTTPException, Request

from ..db import now_iso
from ..schemas import PairRequest, PairResponse, PushRegistration
from ..services.pairing import PairingError, consume_pairing_code
from .deps import get_device

router = APIRouter(tags=["auth"])


@router.get("/setup/status")
async def setup_status(request: Request) -> dict:
    db = request.app.state.db
    row = await db.fetchone("SELECT COUNT(*) AS count FROM devices WHERE revoked_at IS NULL")
    return {"needs_pairing": (row or {"count": 0})["count"] == 0}


@router.post("/pair", response_model=PairResponse)
async def pair(request: Request, body: PairRequest) -> PairResponse:
    client_ip = (request.headers.get("x-forwarded-for") or "").split(",")[0].strip()
    client_ip = client_ip or (request.client.host if request.client else "unknown")
    attempts = request.app.state.pair_attempts.setdefault(client_ip, deque())
    now = time.monotonic()
    while attempts and now - attempts[0] > 60:
        attempts.popleft()
    if len(attempts) >= 10:
        raise HTTPException(status_code=429, detail="too many pairing attempts; retry in a minute")
    attempts.append(now)

    db = request.app.state.db
    try:
        device, token = await consume_pairing_code(
            db, body.code, body.device_name, body.platform
        )
    except PairingError as exc:
        raise HTTPException(status_code=401, detail=str(exc)) from exc
    return PairResponse(
        device_id=device["id"],
        token=token,
        server_version=request.app.state.version,
    )


@router.get("/me")
async def me(device: Annotated[dict, Depends(get_device)]) -> dict:
    return {
        "device_id": device["id"],
        "name": device["name"],
        "platform": device["platform"],
        "created_at": device["created_at"],
        "last_seen_at": device["last_seen_at"],
    }


@router.get("/devices")
async def list_devices(
    request: Request, device: Annotated[dict, Depends(get_device)]
) -> list[dict]:
    db = request.app.state.db
    rows = await db.fetchall(
        "SELECT * FROM devices ORDER BY created_at DESC"
    )
    return [
        {
            "id": row["id"],
            "name": row["name"],
            "platform": row["platform"],
            "created_at": row["created_at"],
            "last_seen_at": row["last_seen_at"],
            "revoked_at": row["revoked_at"],
            "has_push": bool(row["push_token"]),
        }
        for row in rows
    ]


@router.delete("/devices/{device_id}", status_code=204)
async def revoke_device(
    request: Request,
    device_id: str,
    device: Annotated[dict, Depends(get_device)],
) -> None:
    db = request.app.state.db
    row = await db.fetchone("SELECT * FROM devices WHERE id = ?", (device_id,))
    if row is None:
        raise HTTPException(status_code=404, detail="device not found")
    revoked_at = now_iso()
    await db.execute(
        "UPDATE devices SET revoked_at = ? WHERE id = ?", (revoked_at, device_id)
    )
    await db.execute(
        """
        INSERT INTO audit_log(device_id, action, target, created_at)
        VALUES(?, 'device.revoked', ?, ?)
        """,
        (device["id"], device_id, revoked_at),
    )
    await request.app.state.bus.publish(
        {"type": "event", "event": "device.revoked", "payload": {"device_id": device_id}}
    )


@router.put("/devices/{device_id}/push")
async def register_push(
    request: Request,
    device_id: str,
    body: PushRegistration,
    device: Annotated[dict, Depends(get_device)],
) -> dict:
    db = request.app.state.db
    row = await db.fetchone("SELECT * FROM devices WHERE id = ?", (device_id,))
    if row is None:
        raise HTTPException(status_code=404, detail="device not found")
    await db.execute(
        "UPDATE devices SET push_token = ?, push_provider = ? WHERE id = ?",
        (body.token, body.provider, device_id),
    )
    return {"ok": True}
