from __future__ import annotations

import os
from dataclasses import dataclass, field
from pathlib import Path


@dataclass
class Settings:
    workspace_dir: Path = field(
        default_factory=lambda: Path(os.getenv("WORKSPACE_DIR", "/workspace"))
    )
    files_dir: Path = field(default_factory=lambda: Path(os.getenv("FILES_DIR", "/files")))
    executor_token: str = field(
        default_factory=lambda: os.getenv("EXECUTOR_TOKEN", "dev-executor-token")
    )
    max_output_bytes: int = field(
        default_factory=lambda: int(os.getenv("MAX_OUTPUT_BYTES", "200000"))
    )


settings = Settings()
