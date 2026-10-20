from __future__ import annotations

import argparse
import asyncio
import shutil
from datetime import UTC, datetime
from pathlib import Path

from .config import Settings
from .db import Database
from .services.pairing import create_pairing_code


async def _pair(args: argparse.Namespace) -> None:
    settings = Settings()
    settings.ensure_dirs()
    db = Database(settings.db_path)
    await db.connect()
    try:
        code = await create_pairing_code(db, ttl_minutes=args.ttl)
        base = settings.public_base_url or "https://<your-domain>"
        print("Pairing code:", code)
        print("Expires in:", args.ttl, "minutes")
        print("Server:", base)
        print()
        print("Open the app, enter the server URL, then this code.")
    finally:
        await db.close()


async def _devices(args: argparse.Namespace) -> None:
    settings = Settings()
    db = Database(settings.db_path)
    await db.connect()
    try:
        rows = await db.fetchall(
            "SELECT id, name, platform, created_at, last_seen_at, revoked_at FROM devices ORDER BY created_at DESC"
        )
        if not rows:
            print("No devices paired. Run: python -m app.cli pair")
            return
        for row in rows:
            state = "revoked" if row["revoked_at"] else "active"
            print(f"{row['id']}  {state:8}  {row['platform']:8}  {row['name']}  last_seen={row['last_seen_at']}")
    finally:
        await db.close()


async def _revoke(args: argparse.Namespace) -> None:
    settings = Settings()
    db = Database(settings.db_path)
    await db.connect()
    try:
        now = datetime.now(UTC).isoformat(timespec="milliseconds")
        count = await db.execute_rowcount(
            "UPDATE devices SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL",
            (now, args.device_id),
        )
        print("revoked" if count else "device not found or already revoked")
    finally:
        await db.close()


async def _export(args: argparse.Namespace) -> None:
    settings = Settings()
    target = (
        Path(args.output).expanduser().resolve()
        if args.output
        else settings.data_dir / "export"
    )
    target.mkdir(parents=True, exist_ok=True)
    db_path = settings.db_path
    if db_path.exists():
        stamp = datetime.now(UTC).strftime("%Y%m%d-%H%M%S")
        destination = target / f"agent-{stamp}.db"
        source = Database(db_path)
        await source.connect()
        try:
            await source.conn.execute("VACUUM INTO ?", (str(destination),))
        finally:
            await source.close()
    if settings.files_dir.exists():
        shutil.copytree(settings.files_dir, target / "files", dirs_exist_ok=True)
    if settings.memory_path.exists():
        shutil.copy2(settings.memory_path, target / "MEMORY.md")
    print("exported to", target)


def main() -> None:
    parser = argparse.ArgumentParser(prog="agent", description="Personal agent backend CLI")
    sub = parser.add_subparsers(dest="command", required=True)

    pair = sub.add_parser("pair", help="create a one-time pairing code")
    pair.add_argument("--ttl", type=int, default=10, help="minutes the code stays valid")
    pair.set_defaults(func=_pair)

    devices = sub.add_parser("devices", help="list paired devices")
    devices.set_defaults(func=_devices)

    revoke = sub.add_parser("revoke", help="revoke a device")
    revoke.add_argument("device_id")
    revoke.set_defaults(func=_revoke)

    export = sub.add_parser("export", help="export database, files and memory")
    export.add_argument("--output", default=None)
    export.set_defaults(func=_export)

    args = parser.parse_args()
    asyncio.run(args.func(args))


if __name__ == "__main__":
    main()
