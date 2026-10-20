from __future__ import annotations

import asyncio
import json
import logging
from datetime import UTC, datetime
from typing import TYPE_CHECKING, Any

from ..config import Settings
from ..db import Database, now_iso
from ..security import new_id
from . import jobs

if TYPE_CHECKING:
    from ..agent.loop import AgentRuntime

logger = logging.getLogger(__name__)


class Scheduler:
    def __init__(self, db: Database, runtime: "AgentRuntime", settings: Settings):
        self.db = db
        self.runtime = runtime
        self.settings = settings
        self.interval = max(5.0, float(settings.scheduler_interval_seconds))
        self._task: asyncio.Task | None = None
        self._locks: dict[str, asyncio.Lock] = {}

    async def start(self) -> None:
        await self.recover()
        self._task = asyncio.create_task(self._loop())

    async def stop(self) -> None:
        if self._task is not None:
            self._task.cancel()
            try:
                await self._task
            except asyncio.CancelledError:
                pass
            self._task = None

    async def recover(self) -> None:
        rows = await self.db.fetchall(
            "SELECT * FROM jobs WHERE enabled = 1 AND next_run_at IS NULL"
        )
        for row in rows:
            next_at = jobs.next_for_job(row)
            await self.db.execute(
                "UPDATE jobs SET next_run_at = ?, updated_at = ? WHERE id = ?",
                (
                    next_at.isoformat(timespec="milliseconds") if next_at else None,
                    now_iso(),
                    row["id"],
                ),
            )

    async def _loop(self) -> None:
        while True:
            try:
                await self.tick()
            except asyncio.CancelledError:
                raise
            except Exception:  # pragma: no cover - keep the loop alive
                logger.exception("scheduler tick failed")
            await asyncio.sleep(self.interval)

    async def tick(self) -> list[dict[str, Any]]:
        rows = await self.db.fetchall(
            """
            SELECT * FROM jobs
            WHERE enabled = 1 AND next_run_at IS NOT NULL AND next_run_at <= ?
            ORDER BY next_run_at ASC
            """,
            (now_iso(),),
        )
        runs = []
        for row in rows:
            run = await self.run_job(row["id"], trigger="schedule")
            if run is not None:
                runs.append(run)
        return runs

    async def run_job(self, job_id: str, trigger: str = "manual") -> dict[str, Any] | None:
        lock = self._locks.setdefault(job_id, asyncio.Lock())
        if lock.locked():
            return None
        async with lock:
            job = await self.db.fetchone("SELECT * FROM jobs WHERE id = ?", (job_id,))
            if job is None:
                return None
            if trigger == "schedule" and not job["enabled"]:
                return None

            run_id = new_id()
            started = now_iso()
            await self.db.execute(
                """
                INSERT INTO job_runs(id, job_id, status, trigger, started_at)
                VALUES(?, ?, 'running', ?, ?)
                """,
                (run_id, job_id, trigger, started),
            )
            await self.db.execute(
                "UPDATE jobs SET last_status = 'running', last_run_at = ?, updated_at = ? WHERE id = ?",
                (started, started, job_id),
            )

            turn_id = None
            try:
                conversation_id = await self._conversation_for(job)
                prompt = job["prompt"]
                skill_context = await self._skill_context(job)
                if skill_context:
                    prompt = f"{prompt}\n\n## Attached skills\n{skill_context}"

                turn_id = new_id()
                await self.db.execute(
                    """
                    INSERT INTO turns(id, conversation_id, status, client_msg_id, created_at)
                    VALUES(?, ?, 'queued', ?, ?)
                    """,
                    (turn_id, conversation_id, f"job:{job_id}:{run_id}", started),
                )
                turn = await self.db.fetchone("SELECT * FROM turns WHERE id = ?", (turn_id,))
                assert turn is not None
                await self.runtime.append_user_message(turn, prompt)
                await self.runtime.start_turn(turn_id)

                final_turn = await self.db.fetchone(
                    "SELECT * FROM turns WHERE id = ?", (turn_id,)
                )
                status = final_turn["status"] if final_turn else "failed"
                message = await self.db.fetchone(
                    """
                    SELECT content FROM messages
                    WHERE conversation_id = ? AND role = 'assistant'
                    ORDER BY seq DESC LIMIT 1
                    """,
                    (conversation_id,),
                )
                output = (message["content"] if message else "")[:20_000]
                finished = now_iso()
                await self.db.execute(
                    """
                    UPDATE job_runs
                    SET status = ?, turn_id = ?, finished_at = ?, output = ?
                    WHERE id = ?
                    """,
                    (status, turn_id, finished, output, run_id),
                )
                await self._advance(job, status, finished)
                return await self.db.fetchone("SELECT * FROM job_runs WHERE id = ?", (run_id,))
            except Exception as exc:
                logger.exception("job %s failed", job_id)
                finished = now_iso()
                await self.db.execute(
                    """
                    UPDATE job_runs
                    SET status = 'failed', turn_id = ?, finished_at = ?, error = ?
                    WHERE id = ?
                    """,
                    (turn_id, finished, f"{type(exc).__name__}: {exc}"[:2000], run_id),
                )
                await self._advance(job, "failed", finished)
                return await self.db.fetchone("SELECT * FROM job_runs WHERE id = ?", (run_id,))

    async def _conversation_for(self, job: dict[str, Any]) -> str:
        conversation_id = job["conversation_id"]
        if conversation_id:
            existing = await self.db.fetchone(
                "SELECT id FROM conversations WHERE id = ?", (conversation_id,)
            )
            if existing is not None:
                return conversation_id
        conversation_id = new_id()
        created = now_iso()
        title = f"{job['name']} · {datetime.now(UTC).strftime('%Y-%m-%d %H:%M')}"
        await self.db.execute(
            "INSERT INTO conversations(id, title, created_at, updated_at) VALUES(?, ?, ?, ?)",
            (conversation_id, title[:200], created, created),
        )
        return conversation_id

    async def _skill_context(self, job: dict[str, Any]) -> str:
        # Filled in by the skills milestone; jobs are still useful without it.
        try:
            names = json.loads(job.get("skills_json") or "[]")
        except json.JSONDecodeError:
            return ""
        return "" if names else ""

    async def _advance(self, job: dict[str, Any], status: str, finished: str) -> None:
        next_at = jobs.next_for_job(job, after=datetime.now(UTC))
        enabled = bool(job["enabled"]) and next_at is not None
        await self.db.execute(
            """
            UPDATE jobs
            SET last_status = ?, next_run_at = ?, enabled = ?, updated_at = ?
            WHERE id = ?
            """,
            (
                status,
                next_at.isoformat(timespec="milliseconds") if next_at else None,
                1 if enabled else 0,
                finished,
                job["id"],
            ),
        )
