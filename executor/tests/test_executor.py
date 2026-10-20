from __future__ import annotations

from fastapi.testclient import TestClient


def test_health(client: TestClient) -> None:
    response = client.get("/health")
    assert response.status_code == 200
    assert response.json()["status"] == "ok"


def test_requires_token(client: TestClient) -> None:
    assert client.post("/exec", json={"command": "echo x"}).status_code == 401
    assert (
        client.post("/exec", json={"command": "echo x"}, headers={"X-Executor-Token": "bad"}).status_code
        == 401
    )


def test_exec_and_files(client: TestClient, token: dict[str, str]) -> None:
    result = client.post(
        "/exec", json={"command": "echo hello"}, headers=token
    ).json()
    assert result["exit_code"] == 0
    assert result["stdout"] == "hello\n"

    written = client.post(
        "/write",
        json={"path": "notes/a.txt", "content": "line1\nline2\n"},
        headers=token,
    )
    assert written.status_code == 200

    read = client.post(
        "/read", json={"path": "notes/a.txt", "offset": 1}, headers=token
    ).json()
    assert read["content"] == "line2\n"

    patched = client.post(
        "/patch",
        json={"path": "notes/a.txt", "old": "line2", "new": "LINE2"},
        headers=token,
    )
    assert patched.json()["replaced"] == 1

    listing = client.post("/list", json={"path": "notes"}, headers=token).json()
    assert listing["entries"][0]["name"] == "a.txt"


def test_path_traversal_is_rejected(client: TestClient, token: dict[str, str]) -> None:
    for path in ("../../etc/passwd", "/etc/passwd", "/workspace/../etc/passwd"):
        response = client.post("/read", json={"path": path}, headers=token)
        assert response.status_code == 400, path


def test_exec_cwd_must_stay_in_workspace(client: TestClient, token: dict[str, str]) -> None:
    response = client.post(
        "/exec", json={"command": "pwd", "cwd": "/tmp"}, headers=token
    )
    assert response.status_code == 400


def test_timeout(client: TestClient, token: dict[str, str]) -> None:
    response = client.post(
        "/exec", json={"command": "sleep 2", "timeout": 1}, headers=token
    )
    data = response.json()
    assert data["timed_out"] is True
