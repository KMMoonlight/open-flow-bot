from __future__ import annotations

from ...config import Settings
from .base import (
    Done,
    Message,
    Provider,
    ProviderError,
    StreamEvent,
    TextDelta,
    ToolCall,
    ToolCalls,
)
from .mock import MockProvider
from .openai import OpenAIProvider


def build_provider(settings: Settings) -> Provider:
    if settings.model_provider == "openai" and settings.openai_api_key:
        return OpenAIProvider(
            api_key=settings.openai_api_key,
            base_url=settings.openai_base_url,
            timeout=settings.executor_timeout,
        )
    return MockProvider()


__all__ = [
    "Done",
    "Message",
    "MockProvider",
    "OpenAIProvider",
    "Provider",
    "ProviderError",
    "StreamEvent",
    "TextDelta",
    "ToolCall",
    "ToolCalls",
    "build_provider",
]
