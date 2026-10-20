from __future__ import annotations

import re
from dataclasses import dataclass
from datetime import UTC, datetime, timedelta
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

from croniter import croniter

DURATION_RE = re.compile(r"^(\d+)\s*(s|m|h|d)$", re.IGNORECASE)
UNIT_SECONDS = {"s": 1, "m": 60, "h": 3600, "d": 86400}


class ScheduleError(ValueError):
    pass


@dataclass
class ParsedSchedule:
    kind: str  # cron | interval | once
    expression: str
    interval_seconds: int | None = None
    once_at: datetime | None = None


def parse_timezone(name: str) -> ZoneInfo:
    try:
        return ZoneInfo((name or "UTC").strip())
    except ZoneInfoNotFoundError as exc:
        raise ScheduleError(f"unknown timezone: {name}") from exc


def parse_duration(value: str) -> int:
    match = DURATION_RE.match(value.strip())
    if not match:
        raise ScheduleError("duration must look like 30m, 2h or 1d")
    amount = int(match.group(1))
    seconds = amount * UNIT_SECONDS[match.group(2).lower()]
    if seconds < 10:
        raise ScheduleError("duration must be at least 10 seconds")
    return seconds


def parse_schedule(schedule: str, timezone: str = "UTC") -> ParsedSchedule:
    value = (schedule or "").strip()
    if not value:
        raise ScheduleError("schedule is required")
    tz = parse_timezone(timezone)

    if value.lower().startswith("every "):
        seconds = parse_duration(value[6:])
        return ParsedSchedule(kind="interval", expression=value, interval_seconds=seconds)

    if value.lower().startswith("in "):
        seconds = parse_duration(value[3:])
        return ParsedSchedule(
            kind="once",
            expression=value,
            once_at=datetime.now(UTC) + timedelta(seconds=seconds),
        )

    if value.lower().startswith("at "):
        raw = value[3:].strip()
        try:
            moment = datetime.fromisoformat(raw)
        except ValueError as exc:
            raise ScheduleError("one-shot time must be ISO-8601, e.g. 2026-11-01T09:00") from exc
        if moment.tzinfo is None:
            moment = moment.replace(tzinfo=tz)
        return ParsedSchedule(kind="once", expression=value, once_at=moment.astimezone(UTC))

    try:
        croniter(value, datetime.now(tz))
    except (ValueError, KeyError) as exc:
        raise ScheduleError(
            "schedule must be a cron expression, 'every 2h', 'in 30m' or 'at <ISO time>'"
        ) from exc
    return ParsedSchedule(kind="cron", expression=value)


def next_run_at(parsed: ParsedSchedule, timezone: str = "UTC", after: datetime | None = None) -> datetime | None:
    now = after or datetime.now(UTC)
    if parsed.kind == "interval":
        assert parsed.interval_seconds is not None
        return now + timedelta(seconds=parsed.interval_seconds)
    if parsed.kind == "once":
        if parsed.once_at is None or parsed.once_at <= now:
            return None
        return parsed.once_at
    tz = parse_timezone(timezone)
    next_local = croniter(parsed.expression, now.astimezone(tz)).get_next(datetime)
    if next_local.tzinfo is None:
        next_local = next_local.replace(tzinfo=tz)
    return next_local.astimezone(UTC)
