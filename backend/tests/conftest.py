from __future__ import annotations

from pathlib import Path

import pytest
from app.config import Settings
from app.main import create_app
from app.services.pairing import create_pairing_code
from fastapi.testclient import TestClient


class FakeExecutor:
    def __init__(self) -> None:
        self.calls: list[dict] = []

    async def exec(self, command: str, cwd: str | None = None, timeout: int = 60) -> dict:
        self.calls.append({"command": command, "cwd": cwd, "timeout": timeout})
        return {
            "exit_code": 0,
            "stdout": f"ran: {command}",
            "stderr": "",
            "timed_out": False,
            "truncated": False,
        }

    async def read(self, path: str, offset: int = 0, limit: int = 20000) -> dict:
        return {"path": path, "content": "file contents", "truncated": False}

    async def write(self, path: str, content: str) -> dict:
        return {"path": path, "bytes": len(content.encode())}

    async def patch(self, path: str, old: str, new: str) -> dict:
        return {"path": path, "replaced": 1}

    async def list(self, path: str = ".") -> dict:
        return {"path": path, "entries": [{"name": "a.txt", "type": "file", "size": 1}]}

    async def health(self) -> bool:
        return True


@pytest.fixture
def client(tmp_path: Path):
    settings = Settings(
        data_dir=tmp_path,
        turn_inline=True,
        model_provider="mock",
        executor_url="http://127.0.0.1:9",
        approval_mode="dangerous",
        scheduler_enabled=False,
    )
    app = create_app(settings)
    with TestClient(app) as test_client:
        fake = FakeExecutor()
        app.state.executor = fake
        app.state.runtime.executor = fake
        test_client.fake_executor = fake  # type: ignore[attr-defined]
        yield test_client


@pytest.fixture
def auth(client: TestClient) -> dict[str, str]:
    code = client.portal.call(create_pairing_code, client.app.state.db)
    response = client.post(
        "/v1/pair",
        json={"code": code, "device_name": "pytest", "platform": "macos"},
    )
    assert response.status_code == 200, response.text
    token = response.json()["token"]
    return {"Authorization": f"Bearer {token}"}


def create_conversation(client: TestClient, auth: dict[str, str], title: str = "test") -> str:
    response = client.post("/v1/conversations", json={"title": title}, headers=auth)
    assert response.status_code == 201, response.text
    return response.json()["id"]


def send_turn(
    client: TestClient, auth: dict[str, str], conversation_id: str, text: str, client_msg_id: str
) -> dict:
    response = client.post(
        f"/v1/conversations/{conversation_id}/turns",
        json={"text": text, "client_msg_id": client_msg_id},
        headers=auth,
    )
    assert response.status_code == 202, response.text
    return response.json()
