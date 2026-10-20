from __future__ import annotations

import logging
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager

from fastapi import FastAPI

from .agent.loop import AgentRuntime
from .api import approvals, auth, conversations, files, health, jobs, sync, turns, ws
from .api import settings as settings_api
from .config import Settings
from .db import Database, now_iso
from .events import EventBus
from .services.memory import MemoryStore
from .services.scheduler import Scheduler
from .tools.executor_client import ExecutorClient
from .tools.registry import build_registry

VERSION = "0.1.0"


def create_app(config: Settings | None = None) -> FastAPI:
    app_settings = config or Settings()

    @asynccontextmanager
    async def lifespan(app: FastAPI) -> AsyncIterator[None]:
        app_settings.ensure_dirs()
        db = Database(app_settings.db_path)
        await db.connect()
        # Turns are in-process background tasks in this MVP. A restart cannot resume
        # them, so surface that instead of leaving them "running" forever.
        await db.execute(
            """
            UPDATE turns
            SET status = 'interrupted', error = 'server restarted', finished_at = ?
            WHERE status IN ('running', 'queued')
            """,
            (now_iso(),),
        )
        app.state.db = db
        app.state.bus = EventBus()
        app.state.executor = ExecutorClient(
            app_settings.executor_url,
            app_settings.executor_token,
            app_settings.executor_timeout,
        )
        app.state.memory = MemoryStore(app_settings.memory_path)
        app.state.registry = build_registry()
        app.state.runtime = AgentRuntime(
            db,
            app_settings,
            app.state.bus,
            app.state.registry,
            app.state.executor,
            app.state.memory,
        )
        scheduler = Scheduler(db, app.state.runtime, app_settings)
        app.state.runtime.scheduler = scheduler
        app.state.scheduler = scheduler
        if app_settings.scheduler_enabled:
            await scheduler.start()
        logging.getLogger(__name__).info(
            "backend ready: data_dir=%s version=%s", app_settings.data_dir, VERSION
        )
        yield
        if app_settings.scheduler_enabled:
            await scheduler.stop()
        await db.close()

    app = FastAPI(title="Personal Agent Backend", version=VERSION, lifespan=lifespan)
    app.state.settings = app_settings
    app.state.version = VERSION
    app.state.pair_attempts = {}

    app.include_router(health.router, prefix="/v1")
    app.include_router(auth.router, prefix="/v1")
    app.include_router(conversations.router, prefix="/v1")
    app.include_router(turns.router, prefix="/v1")
    app.include_router(approvals.router, prefix="/v1")
    app.include_router(files.router, prefix="/v1")
    app.include_router(sync.router, prefix="/v1")
    app.include_router(settings_api.router, prefix="/v1")
    app.include_router(jobs.router, prefix="/v1")
    app.include_router(ws.router, prefix="/v1")
    return app


app = create_app()
