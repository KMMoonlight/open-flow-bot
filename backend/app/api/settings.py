from __future__ import annotations

import json
from typing import Annotated, Any

from fastapi import APIRouter, Depends, HTTPException, Request

from ..schemas import SettingsUpdate
from .deps import get_device

router = APIRouter(tags=["settings"])

ALLOWED_KEYS = {
    "model_provider",
    "model",
    "approval_mode",
    "max_steps",
    "system_prompt",
    "always_allow_commands",
}


async def read_settings(db) -> dict[str, Any]:
    rows = await db.fetchall("SELECT key, value FROM settings")
    raw = {row["key"]: row["value"] for row in rows}
    always_allow: list[str] = []
    try:
        parsed = json.loads(raw.get("always_allow_commands", "[]"))
        if isinstance(parsed, list):
            always_allow = [str(item) for item in parsed]
    except json.JSONDecodeError:
        pass
    try:
        max_steps = int(raw.get("max_steps", "20"))
    except ValueError:
        max_steps = 20
    return {
        "model_provider": raw.get("model_provider", "mock"),
        "model": raw.get("model", "mock-1"),
        "approval_mode": raw.get("approval_mode", "dangerous"),
        "max_steps": max_steps,
        "system_prompt": raw.get("system_prompt", ""),
        "always_allow_commands": always_allow,
    }


@router.get("/settings")
async def get_settings(
    request: Request, device: Annotated[dict, Depends(get_device)]
) -> dict[str, Any]:
    return await read_settings(request.app.state.db)


@router.put("/settings")
async def update_settings(
    request: Request,
    body: SettingsUpdate,
    device: Annotated[dict, Depends(get_device)],
) -> dict[str, Any]:
    db = request.app.state.db
    values = body.values
    unknown = set(values) - ALLOWED_KEYS
    if unknown:
        raise HTTPException(status_code=400, detail=f"unknown settings: {sorted(unknown)}")

    normalized: dict[str, str] = {}
    if "model_provider" in values:
        provider = str(values["model_provider"])
        if provider not in ("mock", "openai"):
            raise HTTPException(status_code=400, detail="model_provider must be mock or openai")
        if provider == "openai" and not request.app.state.settings.openai_api_key:
            raise HTTPException(
                status_code=400,
                detail="OPENAI_API_KEY is not configured on the server",
            )
        normalized["model_provider"] = provider
        if "model" not in values:
            current = await db.fetchone("SELECT value FROM settings WHERE key = 'model'")
            current_model = current["value"] if current else ""
            if provider == "openai" and current_model in ("", "mock-1"):
                normalized["model"] = request.app.state.settings.openai_model
            if provider == "mock" and current_model == request.app.state.settings.openai_model:
                normalized["model"] = "mock-1"
    if "model" in values:
        model = str(values["model"]).strip()
        if not model or len(model) > 200:
            raise HTTPException(status_code=400, detail="invalid model")
        normalized["model"] = model
    if "approval_mode" in values:
        mode = str(values["approval_mode"])
        if mode not in ("dangerous", "off"):
            raise HTTPException(status_code=400, detail="approval_mode must be dangerous or off")
        normalized["approval_mode"] = mode
    if "max_steps" in values:
        try:
            steps = int(values["max_steps"])
        except (TypeError, ValueError) as exc:
            raise HTTPException(status_code=400, detail="max_steps must be an integer") from exc
        if not 1 <= steps <= 100:
            raise HTTPException(status_code=400, detail="max_steps must be between 1 and 100")
        normalized["max_steps"] = str(steps)
    if "system_prompt" in values:
        prompt = str(values["system_prompt"])
        if len(prompt) > 20_000:
            raise HTTPException(status_code=400, detail="system_prompt is too long")
        normalized["system_prompt"] = prompt
    if "always_allow_commands" in values:
        commands = values["always_allow_commands"]
        if not isinstance(commands, list) or not all(isinstance(item, str) for item in commands):
            raise HTTPException(status_code=400, detail="always_allow_commands must be a list of strings")
        normalized["always_allow_commands"] = json.dumps(commands, ensure_ascii=False)

    for key, value in normalized.items():
        await db.execute(
            """
            INSERT INTO settings(key, value) VALUES(?, ?)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            """,
            (key, value),
        )
    return await read_settings(db)
