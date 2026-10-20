from __future__ import annotations

from pathlib import Path

from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    """Runtime configuration. Every field can be set via env var of the same name."""

    model_config = SettingsConfigDict(env_file=".env", env_file_encoding="utf-8", extra="ignore")

    data_dir: Path = Path("./data")
    executor_url: str = "http://127.0.0.1:8090"
    executor_token: str = "dev-executor-token"
    executor_timeout: float = 120.0

    # "mock" works without any API key and is the default for local smoke tests.
    model_provider: str = "mock"
    openai_api_key: str | None = None
    openai_base_url: str = "https://api.openai.com/v1"
    openai_model: str = "gpt-4o-mini"

    max_steps: int = 20
    scheduler_enabled: bool = True
    scheduler_interval_seconds: float = 15.0
    approval_mode: str = "dangerous"  # "dangerous" | "off"
    approve_all_shell: bool = False
    turn_inline: bool = False

    searxng_url: str | None = None
    public_base_url: str | None = None
    log_level: str = "INFO"

    @property
    def db_path(self) -> Path:
        return self.data_dir / "db" / "agent.db"

    @property
    def memory_path(self) -> Path:
        return self.data_dir / "memory" / "MEMORY.md"

    @property
    def files_dir(self) -> Path:
        return self.data_dir / "files"

    def ensure_dirs(self) -> None:
        for path in (
            self.data_dir / "db",
            self.data_dir / "files",
            self.data_dir / "workspace",
            self.data_dir / "memory",
            self.data_dir / "skills",
            self.data_dir / "logs",
        ):
            path.mkdir(parents=True, exist_ok=True)
