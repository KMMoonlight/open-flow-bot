from __future__ import annotations

from fastapi.testclient import TestClient


def test_get_defaults(client: TestClient, auth: dict[str, str]) -> None:
    data = client.get("/v1/settings", headers=auth).json()
    assert data["model_provider"] == "mock"
    assert data["approval_mode"] == "dangerous"
    assert data["max_steps"] == 20


def test_update_settings(client: TestClient, auth: dict[str, str]) -> None:
    response = client.put(
        "/v1/settings",
        json={"values": {"max_steps": 5, "approval_mode": "dangerous"}},
        headers=auth,
    )
    assert response.status_code == 200, response.text
    assert response.json()["max_steps"] == 5


def test_openai_without_key_is_rejected(client: TestClient, auth: dict[str, str]) -> None:
    response = client.put(
        "/v1/settings",
        json={"values": {"model_provider": "openai"}},
        headers=auth,
    )
    assert response.status_code == 400


def test_unknown_key_is_rejected(client: TestClient, auth: dict[str, str]) -> None:
    response = client.put(
        "/v1/settings", json={"values": {"nope": 1}}, headers=auth
    )
    assert response.status_code == 400
