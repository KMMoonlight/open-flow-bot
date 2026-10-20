from __future__ import annotations

from fastapi.testclient import TestClient


def test_health(client: TestClient) -> None:
    response = client.get("/v1/health")
    assert response.status_code == 200
    assert response.json()["database"] is True


def test_pair_and_me(client: TestClient) -> None:
    from app.services.pairing import create_pairing_code

    code = client.portal.call(create_pairing_code, client.app.state.db)
    response = client.post(
        "/v1/pair",
        json={"code": code, "device_name": "iPhone", "platform": "ios"},
    )
    assert response.status_code == 200
    data = response.json()
    assert data["token"]
    headers = {"Authorization": f"Bearer {data['token']}"}

    me = client.get("/v1/me", headers=headers)
    assert me.status_code == 200
    assert me.json()["name"] == "iPhone"

    devices = client.get("/v1/devices", headers=headers)
    assert devices.status_code == 200
    assert len(devices.json()) == 1
    assert devices.json()[0]["has_push"] is False


def test_pairing_code_is_single_use(client: TestClient) -> None:
    from app.services.pairing import create_pairing_code

    code = client.portal.call(create_pairing_code, client.app.state.db)
    payload = {"code": code, "device_name": "one", "platform": "macos"}
    assert client.post("/v1/pair", json=payload).status_code == 200
    assert client.post("/v1/pair", json=payload).status_code == 401


def test_bad_pairing_code(client: TestClient) -> None:
    response = client.post(
        "/v1/pair",
        json={"code": "ZZZZZZ", "device_name": "x", "platform": "ios"},
    )
    assert response.status_code == 401


def test_missing_token(client: TestClient) -> None:
    assert client.get("/v1/me").status_code == 401
    assert client.get("/v1/conversations").status_code == 401


def test_revoke_device(client: TestClient, auth: dict[str, str]) -> None:
    device_id = client.get("/v1/me", headers=auth).json()["device_id"]
    assert client.delete(f"/v1/devices/{device_id}", headers=auth).status_code == 204
    assert client.get("/v1/me", headers=auth).status_code == 401


def test_push_registration(client: TestClient, auth: dict[str, str]) -> None:
    device_id = client.get("/v1/me", headers=auth).json()["device_id"]
    response = client.put(
        f"/v1/devices/{device_id}/push",
        json={"token": "fcm-token", "provider": "fcm"},
        headers=auth,
    )
    assert response.status_code == 200
    devices = client.get("/v1/devices", headers=auth).json()
    assert devices[0]["has_push"] is True
