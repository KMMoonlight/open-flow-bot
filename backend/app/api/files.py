from __future__ import annotations

import hashlib
import re
from pathlib import Path
from typing import Annotated
from urllib.parse import quote

from fastapi import APIRouter, Depends, File, HTTPException, Query, Request, UploadFile
from fastapi.responses import FileResponse, Response

from ..db import now_iso
from ..security import new_id
from .deps import get_device

router = APIRouter(tags=["files"])

MAX_FILE_BYTES = 50 * 1024 * 1024


@router.post("/files", status_code=201)
async def upload_file(
    request: Request,
    device: Annotated[dict, Depends(get_device)],
    file: UploadFile = File(...),
) -> dict:
    data = await file.read(MAX_FILE_BYTES + 1)
    if len(data) > MAX_FILE_BYTES:
        raise HTTPException(status_code=413, detail="file is larger than 50MB")
    digest = hashlib.sha256(data).hexdigest()
    file_id = new_id()
    files_dir: Path = request.app.state.settings.files_dir
    files_dir.mkdir(parents=True, exist_ok=True)
    path = files_dir / digest
    if not path.exists():
        path.write_bytes(data)
    name = (file.filename or "upload.bin")[:200]
    mime = file.content_type or "application/octet-stream"
    created = now_iso()
    await request.app.state.db.execute(
        """
        INSERT INTO files(id, sha256, name, mime, size, path, created_at)
        VALUES(?, ?, ?, ?, ?, ?, ?)
        """,
        (file_id, digest, name, mime, len(data), str(path), created),
    )
    return {
        "id": file_id,
        "name": name,
        "mime": mime,
        "size": len(data),
        "sha256": digest,
        "created_at": created,
    }


@router.get("/files")
async def list_files(
    request: Request, device: Annotated[dict, Depends(get_device)]
) -> list[dict]:
    rows = await request.app.state.db.fetchall(
        "SELECT * FROM files ORDER BY created_at DESC LIMIT 100"
    )
    return [
        {
            "id": row["id"],
            "name": row["name"],
            "mime": row["mime"],
            "size": row["size"],
            "created_at": row["created_at"],
        }
        for row in rows
    ]


@router.get("/files/{file_id}")
async def download_file(
    request: Request,
    file_id: str,
    device: Annotated[dict, Depends(get_device)],
    download: bool = Query(default=False),
):
    db = request.app.state.db
    row = await db.fetchone("SELECT * FROM files WHERE id = ?", (file_id,))
    if row is None:
        raise HTTPException(status_code=404, detail="file not found")
    files_dir: Path = request.app.state.settings.files_dir
    path = Path(row["path"]).resolve()
    if not path.is_relative_to(files_dir.resolve()) or not path.exists():
        raise HTTPException(status_code=404, detail="file is missing")

    disposition = "attachment" if download else "inline"
    safe_name = quote(row["name"])
    headers = {
        "Accept-Ranges": "bytes",
        "Content-Disposition": f"{disposition}; filename*=UTF-8''{safe_name}",
    }
    range_header = request.headers.get("range")
    if range_header:
        match = re.match(r"bytes=(\d*)-(\d*)", range_header)
        if not match:
            raise HTTPException(status_code=416, detail="invalid range")
        size = path.stat().st_size
        start = int(match.group(1) or 0)
        end = int(match.group(2) or (size - 1))
        end = min(end, size - 1)
        if start > end or start >= size:
            raise HTTPException(status_code=416, detail="range out of bounds")
        with path.open("rb") as handle:
            handle.seek(start)
            chunk = handle.read(end - start + 1)
        headers["Content-Range"] = f"bytes {start}-{end}/{size}"
        return Response(
            chunk, status_code=206, media_type=row["mime"], headers=headers
        )
    return FileResponse(path, media_type=row["mime"], headers=headers)
