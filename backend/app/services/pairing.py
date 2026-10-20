from __future__ import annotations

import json
from datetime import UTC, datetime, timedelta

from ..db import Database, now_iso
from ..security import hash_token, new_id, new_pairing_code, new_token


class PairingError(Exception):
    pass


async def create_pairing_code(db: Database, ttl_minutes: int = 10) -> str:
    code = new_pairing_code()
    created = now_iso()
    expires = (datetime.now(UTC) + timedelta(minutes=ttl_minutes)).isoformat(
        timespec="milliseconds"
    )
    await db.execute(
        "INSERT INTO pairing_codes(code, created_at, expires_at) VALUES(?, ?, ?)",
        (code, created, expires),
    )
    return code


async def consume_pairing_code(
    db: Database, code: str, device_name: str, platform: str
) -> tuple[dict, str]:
    normalized = code.strip().upper()
    row = await db.fetchone("SELECT * FROM pairing_codes WHERE code = ?", (normalized,))
    if row is None or row["used_at"] is not None:
        raise PairingError("invalid or expired pairing code")
    if row["expires_at"] < now_iso():
        raise PairingError("invalid or expired pairing code")

    # Claim the code atomically. If another request won the race, rowcount is 0.
    claimed = await db.execute_rowcount(
        "UPDATE pairing_codes SET used_at = ? WHERE code = ? AND used_at IS NULL",
        (now_iso(), normalized),
    )
    if claimed != 1:
        raise PairingError("invalid or expired pairing code")

    device_id = new_id()
    token = new_token()
    created = now_iso()
    await db.execute(
        """
        INSERT INTO devices(id, name, platform, token_hash, created_at, last_seen_at)
        VALUES(?, ?, ?, ?, ?, ?)
        """,
        (device_id, device_name.strip()[:80], platform.strip()[:40], hash_token(token), created, created),
    )
    await db.execute(
        """
        INSERT INTO audit_log(device_id, action, target, detail_json, created_at)
        VALUES(?, 'device.paired', ?, ?, ?)
        """,
        (device_id, device_id, json.dumps({"platform": platform.strip()[:40]}, ensure_ascii=False), created),
    )
    device = await db.fetchone("SELECT * FROM devices WHERE id = ?", (device_id,))
    assert device is not None
    return device, token
