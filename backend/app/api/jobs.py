from __future__ import annotations

import asyncio
from typing import Annotated

from fastapi import APIRouter, Depends, HTTPException, Request

from ..schemas import JobCreate, JobUpdate
from ..services import jobs as job_service
from ..services.schedules import ScheduleError
from .deps import get_device, get_runtime

router = APIRouter(tags=["jobs"])


@router.get("/jobs")
async def list_jobs(
    request: Request, device: Annotated[dict, Depends(get_device)]
) -> list[dict]:
    rows = await job_service.list_jobs(request.app.state.db)
    return [job_service.serialize_job(row) for row in rows]


@router.post("/jobs", status_code=201)
async def create_job(
    request: Request,
    body: JobCreate,
    device: Annotated[dict, Depends(get_device)],
) -> dict:
    db = request.app.state.db
    if body.conversation_id:
        exists = await db.fetchone(
            "SELECT id FROM conversations WHERE id = ? AND archived_at IS NULL",
            (body.conversation_id,),
        )
        if exists is None:
            raise HTTPException(status_code=404, detail="conversation not found")
    try:
        row = await job_service.create_job(
            db,
            name=body.name,
            schedule=body.schedule,
            prompt=body.prompt,
            timezone=body.timezone,
            conversation_id=body.conversation_id,
            skills=body.skills,
            enabled=body.enabled,
        )
    except ScheduleError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    return job_service.serialize_job(row)


@router.get("/jobs/{job_id}")
async def get_job(
    request: Request, job_id: str, device: Annotated[dict, Depends(get_device)]
) -> dict:
    row = await request.app.state.db.fetchone("SELECT * FROM jobs WHERE id = ?", (job_id,))
    if row is None:
        raise HTTPException(status_code=404, detail="job not found")
    return job_service.serialize_job(row)


@router.patch("/jobs/{job_id}")
async def update_job(
    request: Request,
    job_id: str,
    body: JobUpdate,
    device: Annotated[dict, Depends(get_device)],
) -> dict:
    values = body.model_dump(exclude_unset=True)
    try:
        row = await job_service.update_job(request.app.state.db, job_id, **values)
    except ScheduleError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    if row is None:
        raise HTTPException(status_code=404, detail="job not found")
    return job_service.serialize_job(row)


@router.delete("/jobs/{job_id}", status_code=204)
async def delete_job(
    request: Request, job_id: str, device: Annotated[dict, Depends(get_device)]
) -> None:
    deleted = await job_service.delete_job(request.app.state.db, job_id)
    if not deleted:
        raise HTTPException(status_code=404, detail="job not found")


@router.get("/jobs/{job_id}/runs")
async def list_runs(
    request: Request, job_id: str, device: Annotated[dict, Depends(get_device)]
) -> list[dict]:
    rows = await job_service.list_runs(request.app.state.db, job_id)
    return [
        {
            "id": row["id"],
            "job_id": row["job_id"],
            "status": row["status"],
            "trigger": row["trigger"],
            "turn_id": row["turn_id"],
            "started_at": row["started_at"],
            "finished_at": row["finished_at"],
            "output": row["output"],
            "error": row["error"],
        }
        for row in rows
    ]


@router.post("/jobs/{job_id}/run", status_code=202)
async def run_job(
    request: Request, job_id: str, device: Annotated[dict, Depends(get_device)]
) -> dict:
    db = request.app.state.db
    row = await db.fetchone("SELECT * FROM jobs WHERE id = ?", (job_id,))
    if row is None:
        raise HTTPException(status_code=404, detail="job not found")
    scheduler = request.app.state.scheduler
    if request.app.state.settings.turn_inline:
        run = await scheduler.run_job(job_id, trigger="manual")
        return {"status": "completed", "run": run}
    asyncio.create_task(scheduler.run_job(job_id, trigger="manual"))
    return {"status": "triggered"}
