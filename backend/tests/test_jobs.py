from __future__ import annotations

from datetime import UTC, datetime, timedelta

from fastapi.testclient import TestClient

from tests.conftest import create_conversation, send_turn


def create_job(client: TestClient, auth: dict[str, str], **overrides) -> dict:
    payload = {
        "name": "morning report",
        "schedule": "every 1h",
        "prompt": "/shell echo job-ok",
        "timezone": "UTC",
    }
    payload.update(overrides)
    response = client.post("/v1/jobs", json=payload, headers=auth)
    assert response.status_code == 201, response.text
    return response.json()


def test_job_crud(client: TestClient, auth: dict[str, str]) -> None:
    job = create_job(client, auth)
    assert job["kind"] == "interval"
    assert job["next_run_at"]
    assert job["enabled"] is True

    listing = client.get("/v1/jobs", headers=auth).json()
    assert len(listing) == 1
    assert listing[0]["id"] == job["id"]

    paused = client.patch(
        f"/v1/jobs/{job['id']}", json={"enabled": False}, headers=auth
    ).json()
    assert paused["enabled"] is False
    assert paused["next_run_at"] is None

    resumed = client.patch(
        f"/v1/jobs/{job['id']}", json={"enabled": True}, headers=auth
    ).json()
    assert resumed["enabled"] is True
    assert resumed["next_run_at"]

    assert client.delete(f"/v1/jobs/{job['id']}", headers=auth).status_code == 204
    assert client.get("/v1/jobs", headers=auth).json() == []


def test_invalid_schedule(client: TestClient, auth: dict[str, str]) -> None:
    response = client.post(
        "/v1/jobs",
        json={"name": "bad", "schedule": "whenever", "prompt": "hi"},
        headers=auth,
    )
    assert response.status_code == 400


def test_once_in_the_past_is_rejected(client: TestClient, auth: dict[str, str]) -> None:
    response = client.post(
        "/v1/jobs",
        json={
            "name": "past",
            "schedule": "at 2020-01-01T00:00:00+00:00",
            "prompt": "hi",
        },
        headers=auth,
    )
    assert response.status_code == 400


def test_run_job_now_creates_turn(client: TestClient, auth: dict[str, str]) -> None:
    job = create_job(client, auth, schedule="in 1h")
    response = client.post(f"/v1/jobs/{job['id']}/run", headers=auth)
    assert response.status_code == 202, response.text
    body = response.json()
    assert body["status"] == "completed"
    run = body["run"]
    assert run["status"] == "completed"
    assert run["turn_id"]

    conversations = client.get("/v1/conversations", headers=auth).json()
    assert any(c["title"].startswith("morning report") for c in conversations)
    conversation = next(c for c in conversations if c["title"].startswith("morning report"))
    messages = client.get(
        f"/v1/conversations/{conversation['id']}/messages", headers=auth
    ).json()["messages"]
    assert messages[0]["role"] == "user"
    assert messages[0]["content"] == "/shell echo job-ok"

    fresh = client.get(f"/v1/jobs/{job['id']}", headers=auth).json()
    assert fresh["enabled"] is False
    assert fresh["next_run_at"] is None


def test_scheduler_tick_runs_due_job(client: TestClient, auth: dict[str, str]) -> None:
    job = create_job(client, auth, schedule="every 1h")
    past = (datetime.now(UTC) - timedelta(minutes=1)).isoformat(timespec="milliseconds")

    async def make_due() -> None:
        await client.app.state.db.execute(
            "UPDATE jobs SET next_run_at = ? WHERE id = ?", (past, job["id"])
        )

    client.portal.call(make_due)
    runs = client.portal.call(client.app.state.scheduler.tick)
    assert len(runs) == 1
    assert runs[0]["status"] == "completed"

    fresh = client.get(f"/v1/jobs/{job['id']}", headers=auth).json()
    assert fresh["last_status"] == "completed"
    assert fresh["next_run_at"]


def test_job_can_target_existing_conversation(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth, title="target")
    job = create_job(client, auth, conversation_id=conversation_id, schedule="in 1h")
    client.post(f"/v1/jobs/{job['id']}/run", headers=auth)
    messages = client.get(
        f"/v1/conversations/{conversation_id}/messages", headers=auth
    ).json()["messages"]
    assert any(m["content"] == "/shell echo job-ok" for m in messages)


def test_send_turn_still_works_with_scheduler_disabled(
    client: TestClient, auth: dict[str, str]
) -> None:
    conversation_id = create_conversation(client, auth)
    turn = send_turn(client, auth, conversation_id, "hello", "sched-off")
    assert turn["status"] == "completed"
