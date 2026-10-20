from __future__ import annotations

from typing import Any, Literal

from pydantic import BaseModel, Field


class PairRequest(BaseModel):
    code: str = Field(min_length=4, max_length=16)
    device_name: str = Field(min_length=1, max_length=80)
    platform: str = Field(default="unknown", max_length=40)


class PairResponse(BaseModel):
    device_id: str
    token: str
    server_version: str


class ConversationCreate(BaseModel):
    title: str | None = Field(default=None, max_length=200)


class TurnCreate(BaseModel):
    text: str = Field(min_length=1, max_length=200_000)
    client_msg_id: str = Field(min_length=1, max_length=128)
    attachments: list[str] = Field(default_factory=list)


class DecisionRequest(BaseModel):
    decision: Literal["allow_once", "allow_always", "deny"]


class PushRegistration(BaseModel):
    token: str = Field(min_length=1, max_length=4096)
    provider: Literal["apns", "fcm"] = "fcm"


class SettingsUpdate(BaseModel):
    values: dict[str, Any]


class JobCreate(BaseModel):
    name: str = Field(min_length=1, max_length=100)
    schedule: str = Field(min_length=1, max_length=200)
    prompt: str = Field(min_length=1, max_length=20_000)
    timezone: str = Field(default="UTC", max_length=80)
    conversation_id: str | None = None
    skills: list[str] = Field(default_factory=list)
    enabled: bool = True


class JobUpdate(BaseModel):
    name: str | None = Field(default=None, min_length=1, max_length=100)
    schedule: str | None = Field(default=None, min_length=1, max_length=200)
    prompt: str | None = Field(default=None, min_length=1, max_length=20_000)
    timezone: str | None = Field(default=None, max_length=80)
    conversation_id: str | None = None
    skills: list[str] | None = None
    enabled: bool | None = None
