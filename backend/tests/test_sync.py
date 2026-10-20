from __future__ import annotations

from fastapi.testclient import TestClient

from tests.conftest import create_conversation, send_turn


def test_sync_initial_and_incremental(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth)
    send_turn(client, auth, conversation_id, "hello", "s1")

    initial = client.get("/v1/sync?since_seq=0", headers=auth).json()
    assert initial["last_seq"] > 0
    assert any(c["id"] == conversation_id for c in initial["conversations"])
    assert any(m["conversation_id"] == conversation_id for m in initial["messages"])
    assert initial["settings"]["model_provider"] == "mock"

    incremental = client.get(
        f"/v1/sync?since_seq={initial['last_seq']}", headers=auth
    ).json()
    assert incremental["messages"] == []
    assert incremental["last_seq"] >= initial["last_seq"]


def test_sync_includes_pending_approvals(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth)
    send_turn(client, auth, conversation_id, "/shell rm -rf /tmp/x", "s2")
    data = client.get("/v1/sync?since_seq=0", headers=auth).json()
    assert len(data["approvals"]) == 1
    assert data["approvals"][0]["status"] == "pending"
