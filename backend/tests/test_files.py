from __future__ import annotations

from fastapi.testclient import TestClient


def test_upload_download_and_range(client: TestClient, auth: dict[str, str]) -> None:
    response = client.post(
        "/v1/files",
        files={"file": ("hello.txt", b"hello world", "text/plain")},
        headers=auth,
    )
    assert response.status_code == 201, response.text
    file_id = response.json()["id"]

    download = client.get(f"/v1/files/{file_id}", headers=auth)
    assert download.status_code == 200
    assert download.content == b"hello world"
    assert download.headers["accept-ranges"] == "bytes"

    partial = client.get(
        f"/v1/files/{file_id}", headers={**auth, "Range": "bytes=0-4"}
    )
    assert partial.status_code == 206
    assert partial.content == b"hello"
    assert partial.headers["content-range"] == "bytes 0-4/11"

    listing = client.get("/v1/files", headers=auth).json()
    assert listing[0]["name"] == "hello.txt"


def test_files_require_auth(client: TestClient) -> None:
    assert client.post("/v1/files").status_code == 401
