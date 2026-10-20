from __future__ import annotations

import json
from datetime import UTC, datetime
from typing import Any

from ..db import Database, now_iso
from ..security import new_id
from .schedules import ScheduleError, next_run_at, parse_schedule


def serialize_job(row: dict[str, Any]) -> dict[str, Any]:
    try:
        skills = json.loads(row.get("skills_json") or "[]")
    except json.JSONDecodeError:
        skills = []
    return {
        "id": row["id"],
        "name": row["name"],
        "schedule": row["schedule"],
        "kind": row["kind"],
        "timezone": row["timezone"],
        "prompt": row["prompt"],
        "conversation_id": row["conversation_id"],
        "skills": skills,
        "enabled": bool(row["enabled"]),
        "next_run_at": row["next_run_at"],
        "last_run_at": row["last_run_at"],
        "last_status": row["last_status"],
        "created_at": row["created_at"],
        "updated_at": row["updated_at"],
    }


async def create_job(
    db: Database,
    *,
    name: str,
    schedule: str,
    prompt: str,
    timezone: str = "UTC",
    conversation_id: str | None = None,
    skills: list[str] | None = None,
    enabled: bool = True,
) -> dict[str, Any]:
    name = name.strip()
    prompt = prompt.strip()
    if not name or len(name) > 100:
        raise ScheduleError("name must be 1-100 characters")
    if not prompt or len(prompt) > 20_000:
        raise ScheduleError("prompt must be 1-20000 characters")
    parsed = parse_schedule(schedule, timezone)
    next_at = next_run_at(parsed, timezone)
    if parsed.kind == "once" and next_at is None:
        raise ScheduleError("one-shot time is in the past")

    job_id = new_id()
    created = now_iso()
    await db.execute(
        """
        INSERT INTO jobs(
            id, name, schedule, kind, timezone, prompt, conversation_id,
            skills_json, enabled, next_run_at, created_at, updated_at
        ) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        (
            job_id,
            name,
            schedule,
            parsed.kind,
            timezone,
            prompt,
            conversation_id,
            json.dumps(skills or [], ensure_ascii=False),
            1 if enabled else 0,
            next_at.isoformat(timespec="milliseconds") if next_at and enabled else None,
            created,
            created,
        ),
    )
    row = await db.fetchone("SELECT * FROM jobs WHERE id = ?", (job_id,))
    assert row is not None
    return row


async def update_job(
    db: Database,
    job_id: str,
    *,
    name: str | None = None,
    schedule: str | None = None,
    prompt: str | None = None,
    timezone: str | None = None,
    conversation_id: str | None = None,
    skills: list[str] | None = None,
    enabled: bool | None = None,
) -> dict[str, Any] | None:
    row = await db.fetchone("SELECT * FROM jobs WHERE id = ?", (job_id,))
    if row is None:
        return None

    new_name = name.strip() if name is not None else row["name"]
    new_schedule = schedule.strip() if schedule is not None else row["schedule"]
    new_prompt = prompt.strip() if prompt is not None else row["prompt"]
    new_timezone = timezone.strip() if timezone is not None else row["timezone"]
    new_enabled = bool(enabled) if enabled is not None else bool(row["enabled"])
    new_conversation = conversation_id if conversation_id is not None else row["conversation_id"]
    new_skills = skills if skills is not None else json.loads(row["skills_json"] or "[]")

    if not new_name or len(new_name) > 100:
        raise ScheduleError("name must be 1-100 characters")
    if not new_prompt or len(new_prompt) > 20_000:
        raise ScheduleError("prompt must be 1-20000 characters")

    parsed = parse_schedule(new_schedule, new_timezone)
    next_at: datetime | None = None
    if new_enabled:
        current = row["next_run_at"]
        schedule_changed = new_schedule != row["schedule"] or new_timezone != row["timezone"]
        needs_next = (
            schedule_changed
            or not current
            or datetime.fromisoformat(current) <= datetime.now(UTC)
        )
        if needs_next:
            next_at = next_run_at(parsed, new_timezone)
            if parsed.kind == "once" and next_at is None:
                raise ScheduleError("one-shot time is in the past")
        else:
            next_at = datetime.fromisoformat(current)

    await db.execute(
        """
        UPDATE jobs
        SET name = ?, schedule = ?, kind = ?, timezone = ?, prompt = ?,
            conversation_id = ?, skills_json = ?, enabled = ?, next_run_at = ?,
            updated_at = ?
        WHERE id = ?
        """,
        (
            new_name,
            new_schedule,
            parsed.kind,
            new_timezone,
            new_prompt,
            new_conversation,
            json.dumps(new_skills, ensure_ascii=False),
            1 if new_enabled else 0,
            next_at.isoformat(timespec="milliseconds") if next_at else None,
            now_iso(),
            job_id,
        ),
    )
    return await db.fetchone("SELECT * FROM jobs WHERE id = ?", (job_id,))


async def list_jobs(db: Database) -> list[dict[str, Any]]:
    return await db.fetchall("SELECT * FROM jobs ORDER BY created_at DESC")


async def list_runs(db: Database, job_id: str, limit: int = 20) -> list[dict[str, Any]]:
    return await db.fetchall(
        "SELECT * FROM job_runs WHERE job_id = ? ORDER BY started_at DESC LIMIT ?",
        (job_id, limit),
    )


async def delete_job(db: Database, job_id: str) -> bool:
    count = await db.execute_rowcount("DELETE FROM jobs WHERE id = ?", (job_id,))
    return count == 1


def next_for_job(row: dict[str, Any], after: datetime | None = None) -> datetime | None:
    parsed = parse_schedule(row["schedule"], row["timezone"])
    return next_run_at(parsed, row["timezone"], after=after)
