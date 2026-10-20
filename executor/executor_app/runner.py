from __future__ import annotations

import asyncio
import os
import signal

from .config import Settings
from .guard import resolve_path


async def run_command(
    settings: Settings, command: str, cwd: str | None, timeout: int
) -> dict:
    workdir = resolve_path(settings, cwd or ".", allow_files=False, must_exist=True)
    if not workdir.is_dir():
        raise ValueError("cwd is not a directory")

    process = await asyncio.create_subprocess_shell(
        command,
        cwd=str(workdir),
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
        start_new_session=True,
        executable="/bin/bash",
    )
    timed_out = False
    try:
        stdout, stderr = await asyncio.wait_for(process.communicate(), timeout=timeout)
    except TimeoutError:
        timed_out = True
        try:
            os.killpg(os.getpgid(process.pid), signal.SIGKILL)
        except ProcessLookupError:
            pass
        stdout, stderr = await process.communicate()

    cap = settings.max_output_bytes
    return {
        "exit_code": process.returncode,
        "stdout": stdout[:cap].decode("utf-8", "replace"),
        "stderr": stderr[:cap].decode("utf-8", "replace"),
        "timed_out": timed_out,
        "truncated": len(stdout) > cap or len(stderr) > cap,
    }
