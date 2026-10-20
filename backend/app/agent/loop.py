from __future__ import annotations

import asyncio
import json
import logging
import time
from datetime import UTC, datetime, timedelta

from ..config import Settings
from ..db import Database, now_iso, record_event
from ..events import EventBus
from ..security import new_id
from ..services.memory import MemoryStore
from ..tools.builtin import ToolContext
from ..tools.executor_client import ExecutorClient
from ..tools.policy import requires_approval
from ..tools.registry import ToolRegistry
from .providers import Done, Message, TextDelta, ToolCall, ToolCalls, build_provider

logger = logging.getLogger(__name__)

TERMINAL_STATUSES = {"completed", "failed", "cancelled"}
APPROVAL_TTL_MINUTES = 30


class AgentRuntime:
    def __init__(
        self,
        db: Database,
        settings: Settings,
        bus: EventBus,
        registry: ToolRegistry,
        executor: ExecutorClient,
        memory: MemoryStore,
    ):
        self.db = db
        self.settings = settings
        self.bus = bus
        self.registry = registry
        self.executor = executor
        self.memory = memory
        self.scheduler = None

    # ------------------------------------------------------------------ public

    async def start_turn(self, turn_id: str) -> None:
        turn = await self._turn(turn_id)
        if turn is None or turn["status"] != "queued":
            return
        await self.db.execute(
            "UPDATE turns SET status = 'running', started_at = ? WHERE id = ?",
            (now_iso(), turn_id),
        )
        turn["status"] = "running"
        await self._emit(turn, "turn.started", {"status": "running"})
        try:
            await self._loop(turn)
        except asyncio.CancelledError:
            raise
        except Exception as exc:  # pragma: no cover - defensive
            logger.exception("turn %s failed", turn_id)
            await self._fail(turn, f"{type(exc).__name__}: {exc}")

    async def append_user_message(self, turn: dict, text: str) -> int:
        return await self._add_message(turn, "user", text)

    async def resume_turn(self, turn_id: str) -> None:
        turn = await self._turn(turn_id)
        if turn is None or turn["status"] != "waiting_approval":
            return
        approvals = await self.db.fetchall(
            "SELECT * FROM approvals WHERE turn_id = ?", (turn_id,)
        )
        if any(row["status"] == "pending" for row in approvals):
            return

        pending = json.loads(turn["pending_calls_json"] or "[]")
        by_call = {row["tool_call_id"]: row for row in approvals}
        await self.db.execute(
            """
            UPDATE turns
            SET status = 'running', pending_calls_json = NULL,
                started_at = COALESCE(started_at, ?)
            WHERE id = ?
            """,
            (now_iso(), turn_id),
        )
        turn["status"] = "running"
        await self._emit(turn, "turn.started", {"status": "running", "resumed": True})

        try:
            for item in pending:
                call = ToolCall(
                    id=item["id"],
                    name=item["name"],
                    arguments=item.get("arguments") or {},
                    raw_arguments=item.get("raw_arguments") or "",
                )
                approval = by_call.get(call.id)
                if approval and approval["status"] in ("denied", "expired", "cancelled"):
                    await self._record_denial(turn, call, approval["status"])
                else:
                    await self._execute_call(turn, call)
            await self._loop(turn)
        except asyncio.CancelledError:
            raise
        except Exception as exc:  # pragma: no cover - defensive
            logger.exception("turn %s resume failed", turn_id)
            await self._fail(turn, f"{type(exc).__name__}: {exc}")

    async def cancel_turn(self, turn_id: str) -> dict | None:
        turn = await self._turn(turn_id)
        if turn is None:
            return None
        if turn["status"] in TERMINAL_STATUSES:
            return turn
        await self.db.execute(
            """
            UPDATE turns
            SET cancel_requested = 1, status = 'cancelled', finished_at = ?
            WHERE id = ?
            """,
            (now_iso(), turn_id),
        )
        await self.db.execute(
            "UPDATE approvals SET status = 'cancelled' WHERE turn_id = ? AND status = 'pending'",
            (turn_id,),
        )
        await self._emit(turn, "turn.cancelled", {})
        return await self._turn(turn_id)

    async def maybe_resume(self, turn_id: str) -> None:
        rows = await self.db.fetchall(
            "SELECT status FROM approvals WHERE turn_id = ?", (turn_id,)
        )
        if rows and any(row["status"] == "pending" for row in rows):
            return
        await self.resume_turn(turn_id)

    # ------------------------------------------------------------------- loop

    async def _loop(self, turn: dict) -> None:
        db_settings = await self._db_settings()
        effective = self._effective_settings(db_settings)
        max_steps = int(db_settings.get("max_steps") or self.settings.max_steps)
        model = db_settings.get("model") or self.settings.openai_model

        for _ in range(max_steps):
            if await self._cancel_if_requested(turn):
                return

            history = await self._history(turn["conversation_id"], db_settings)
            provider = build_provider(effective)
            message_id = new_id()
            text_parts: list[str] = []
            calls: list[ToolCall] = []

            async for event in provider.stream(history, self.registry.schemas(), model):
                if isinstance(event, TextDelta):
                    text_parts.append(event.text)
                    await self.bus.publish(
                        {
                            "type": "delta",
                            "turn_id": turn["id"],
                            "message_id": message_id,
                            "delta": event.text,
                        }
                    )
                elif isinstance(event, ToolCalls):
                    calls = event.calls
                elif isinstance(event, Done):
                    pass

            text = "".join(text_parts)
            if text or calls:
                await self._add_message(
                    turn,
                    "assistant",
                    text,
                    tool_calls=calls,
                    message_id=message_id,
                )

            if not calls:
                await self._complete(turn)
                return

            always_allow = await self._always_allow(db_settings)
            decisions = [
                (call, requires_approval(call.name, call.arguments, effective, always_allow))
                for call in calls
            ]
            if any(required for _, (required, _) in decisions):
                await self._suspend(turn, calls, decisions)
                return

            for call in calls:
                if await self._cancel_if_requested(turn):
                    return
                await self._execute_call(turn, call)

        await self._fail(turn, "maximum number of steps reached")

    # ----------------------------------------------------------------- helpers

    async def _db_settings(self) -> dict[str, str]:
        rows = await self.db.fetchall("SELECT key, value FROM settings")
        return {row["key"]: row["value"] for row in rows}

    def _effective_settings(self, db_settings: dict[str, str]) -> Settings:
        return self.settings.model_copy(
            update={
                "model_provider": db_settings.get(
                    "model_provider", self.settings.model_provider
                ),
                "approval_mode": db_settings.get(
                    "approval_mode", self.settings.approval_mode
                ),
            }
        )

    async def _always_allow(self, db_settings: dict[str, str]) -> list[str]:
        try:
            value = json.loads(db_settings.get("always_allow_commands") or "[]")
            return [str(item) for item in value] if isinstance(value, list) else []
        except json.JSONDecodeError:
            return []

    async def _turn(self, turn_id: str) -> dict | None:
        return await self.db.fetchone("SELECT * FROM turns WHERE id = ?", (turn_id,))

    async def _history(self, conversation_id: str, db_settings: dict[str, str]) -> list[Message]:
        rows = await self.db.fetchall(
            """
            SELECT * FROM messages
            WHERE conversation_id = ?
            ORDER BY seq DESC
            LIMIT 120
            """,
            (conversation_id,),
        )
        rows.reverse()
        # Never start a prompt with a tool result: its matching assistant tool_call
        # may have been cut off by the history window.
        while rows and (
            rows[0]["role"] == "tool"
            or (rows[0]["role"] == "assistant" and rows[0].get("tool_calls_json"))
        ):
            rows.pop(0)
        base = db_settings.get("system_prompt") or (
            "You are a personal agent running on the user's server."
        )
        memory = self.memory.read() or "(empty)"
        system = (
            f"{base}\n\n"
            "## Workspace\n"
            "/workspace is your working directory. /files contains files uploaded by the user.\n\n"
            f"## Long-term memory\n{memory}"
        )
        messages = [Message(role="system", content=system)]
        for row in rows:
            role = row["role"]
            if role == "assistant":
                calls = self._load_calls(row.get("tool_calls_json"))
                messages.append(
                    Message(role="assistant", content=row["content"] or "", tool_calls=calls)
                )
            elif role == "tool":
                messages.append(
                    Message(
                        role="tool",
                        content=row["content"] or "",
                        tool_call_id=row["tool_call_id"],
                    )
                )
            else:
                messages.append(Message(role=role, content=row["content"] or ""))
        return messages

    @staticmethod
    def _load_calls(raw: str | None) -> list[ToolCall]:
        if not raw:
            return []
        try:
            items = json.loads(raw)
        except json.JSONDecodeError:
            return []
        return [
            ToolCall(
                id=item.get("id", ""),
                name=item.get("name", ""),
                arguments=item.get("arguments") or {},
                raw_arguments=item.get("raw_arguments") or "",
            )
            for item in items
            if isinstance(item, dict)
        ]

    async def _add_message(
        self,
        turn: dict,
        role: str,
        content: str,
        *,
        tool_calls: list[ToolCall] | None = None,
        tool_call_id: str | None = None,
        message_id: str | None = None,
    ) -> int:
        message_id = message_id or new_id()
        created = now_iso()
        calls_json = None
        if tool_calls:
            calls_json = json.dumps(
                [
                    {
                        "id": call.id,
                        "name": call.name,
                        "arguments": call.arguments,
                        "raw_arguments": call.raw_arguments,
                    }
                    for call in tool_calls
                ],
                ensure_ascii=False,
            )
        seq = await self.db.execute(
            """
            INSERT INTO messages(
                id, conversation_id, turn_id, role, content, tool_calls_json,
                tool_call_id, created_at
            ) VALUES(?, ?, ?, ?, ?, ?, ?, ?)
            """,
            (
                message_id,
                turn["conversation_id"],
                turn["id"],
                role,
                content,
                calls_json,
                tool_call_id,
                created,
            ),
        )
        await self.db.execute(
            "UPDATE conversations SET updated_at = ? WHERE id = ?",
            (created, turn["conversation_id"]),
        )
        event = await record_event(
            self.db,
            "message.created",
            conversation_id=turn["conversation_id"],
            turn_id=turn["id"],
            message_seq=seq,
            payload={"message_id": message_id, "role": role},
        )
        await self._publish(event)
        return seq

    async def _execute_call(self, turn: dict, call: ToolCall) -> str:
        await self._emit(
            turn,
            "tool.started",
            {
                "tool_call_id": call.id,
                "tool": call.name,
                "arguments": call.arguments,
            },
        )
        started = time.monotonic()
        context = ToolContext(
            settings=self.settings,
            executor=self.executor,
            memory=self.memory,
        )
        result = await self.registry.execute(call.name, call.arguments, context)
        duration_ms = int((time.monotonic() - started) * 1000)
        await self._add_message(turn, "tool", result, tool_call_id=call.id)
        status = "error" if self._is_error(result) else "ok"
        await self._emit(
            turn,
            "tool.finished",
            {
                "tool_call_id": call.id,
                "tool": call.name,
                "status": status,
                "duration_ms": duration_ms,
                "output_preview": result[:1000],
            },
        )
        return result

    async def _record_denial(self, turn: dict, call: ToolCall, status: str) -> None:
        result = json.dumps(
            {"error": "denied", "message": f"User denied this action ({status})."},
            ensure_ascii=False,
        )
        await self._add_message(turn, "tool", result, tool_call_id=call.id)
        await self._emit(
            turn,
            "tool.finished",
            {
                "tool_call_id": call.id,
                "tool": call.name,
                "status": "denied",
                "duration_ms": 0,
                "output_preview": result,
            },
        )

    async def _suspend(
        self,
        turn: dict,
        calls: list[ToolCall],
        decisions: list[tuple[ToolCall, tuple[bool, str | None]]],
    ) -> None:
        pending = [
            {
                "id": call.id,
                "name": call.name,
                "arguments": call.arguments,
                "raw_arguments": call.raw_arguments,
            }
            for call in calls
        ]
        await self.db.execute(
            "UPDATE turns SET status = 'waiting_approval', pending_calls_json = ? WHERE id = ?",
            (json.dumps(pending, ensure_ascii=False), turn["id"]),
        )
        turn["status"] = "waiting_approval"
        expires_at = (
            datetime.now(UTC) + timedelta(minutes=APPROVAL_TTL_MINUTES)
        ).isoformat(timespec="milliseconds")
        asked = 0
        for call, (required, reason) in decisions:
            if not required:
                continue
            approval_id = new_id()
            await self.db.execute(
                """
                INSERT INTO approvals(
                    id, turn_id, tool_call_id, tool_name, action_json, reason,
                    status, expires_at, created_at
                ) VALUES(?, ?, ?, ?, ?, ?, 'pending', ?, ?)
                """,
                (
                    approval_id,
                    turn["id"],
                    call.id,
                    call.name,
                    json.dumps(call.arguments, ensure_ascii=False),
                    reason,
                    expires_at,
                    now_iso(),
                ),
            )
            asked += 1
            await self._emit(
                turn,
                "approval.requested",
                {
                    "approval_id": approval_id,
                    "tool_call_id": call.id,
                    "tool": call.name,
                    "arguments": call.arguments,
                    "reason": reason,
                    "expires_at": expires_at,
                },
            )
        await self._emit(turn, "turn.waiting_approval", {"approvals": asked})

    async def _complete(self, turn: dict) -> None:
        current = await self._turn(turn["id"])
        if current and current["status"] == "cancelled":
            return
        await self.db.execute(
            "UPDATE turns SET status = 'completed', finished_at = ? WHERE id = ?",
            (now_iso(), turn["id"]),
        )
        await self._emit(turn, "turn.completed", {})

    async def _fail(self, turn: dict, message: str) -> None:
        current = await self._turn(turn["id"])
        if current and current["status"] == "cancelled":
            return
        await self.db.execute(
            "UPDATE turns SET status = 'failed', error = ?, finished_at = ? WHERE id = ?",
            (message[:2000], now_iso(), turn["id"]),
        )
        await self._emit(turn, "turn.failed", {"error": message[:2000]})

    async def _cancel_if_requested(self, turn: dict) -> bool:
        current = await self._turn(turn["id"])
        if current is None:
            return True
        if current["status"] == "cancelled":
            return True
        if not current["cancel_requested"]:
            return False
        await self.db.execute(
            "UPDATE turns SET status = 'cancelled', finished_at = ? WHERE id = ?",
            (now_iso(), turn["id"]),
        )
        await self.db.execute(
            "UPDATE approvals SET status = 'cancelled' WHERE turn_id = ? AND status = 'pending'",
            (turn["id"],),
        )
        await self._emit(turn, "turn.cancelled", {})
        return True

    async def _emit(self, turn: dict, event_type: str, payload: dict | None = None) -> None:
        event = await record_event(
            self.db,
            event_type,
            conversation_id=turn["conversation_id"],
            turn_id=turn["id"],
            payload=payload or {},
        )
        await self._publish(event)

    async def _publish(self, event: dict) -> None:
        await self.bus.publish(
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

    @staticmethod
    def _is_error(result: str) -> bool:
        try:
            parsed = json.loads(result)
            return isinstance(parsed, dict) and "error" in parsed
        except (json.JSONDecodeError, TypeError):
            return False
