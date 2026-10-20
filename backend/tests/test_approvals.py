from __future__ import annotations

from fastapi.testclient import TestClient

from tests.conftest import create_conversation, send_turn


def pending(client: TestClient, auth: dict[str, str]) -> list[dict]:
    return client.get("/v1/approvals?status=pending", headers=auth).json()


def test_dangerous_command_suspends_turn(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth)
    turn = send_turn(client, auth, conversation_id, "/shell rm -rf /tmp/x", "a1")
    assert turn["status"] == "waiting_approval"
    assert client.fake_executor.calls == []  # type: ignore[attr-defined]

    approvals = pending(client, auth)
    assert len(approvals) == 1
    assert approvals[0]["tool"] == "shell"
    assert approvals[0]["action"]["command"] == "rm -rf /tmp/x"


def test_allow_once_resumes_turn(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth)
    turn = send_turn(client, auth, conversation_id, "/shell rm -rf /tmp/x", "a2")
    approval_id = pending(client, auth)[0]["id"]

    response = client.post(
        f"/v1/approvals/{approval_id}/decision",
        json={"decision": "allow_once"},
        headers=auth,
    )
    assert response.status_code == 200
    assert response.json()["status"] == "allowed"

    final = client.get(f"/v1/turns/{turn['id']}", headers=auth).json()
    assert final["status"] == "completed"
    assert client.fake_executor.calls[0]["command"] == "rm -rf /tmp/x"  # type: ignore[attr-defined]


def test_deny_completes_without_execution(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth)
    turn = send_turn(client, auth, conversation_id, "/shell rm -rf /tmp/x", "a3")
    approval_id = pending(client, auth)[0]["id"]

    client.post(
        f"/v1/approvals/{approval_id}/decision",
        json={"decision": "deny"},
        headers=auth,
    )
    final = client.get(f"/v1/turns/{turn['id']}", headers=auth).json()
    assert final["status"] == "completed"
    assert client.fake_executor.calls == []  # type: ignore[attr-defined]

    messages = client.get(
        f"/v1/conversations/{conversation_id}/messages", headers=auth
    ).json()["messages"]
    tool_messages = [m for m in messages if m["role"] == "tool"]
    assert tool_messages and "denied" in tool_messages[0]["content"]


def test_allow_always_skips_next_time(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth)
    send_turn(client, auth, conversation_id, "/shell rm -rf /tmp/x", "a4")
    approval_id = pending(client, auth)[0]["id"]
    client.post(
        f"/v1/approvals/{approval_id}/decision",
        json={"decision": "allow_always"},
        headers=auth,
    )

    second = send_turn(client, auth, conversation_id, "/shell rm -rf /tmp/x", "a5")
    assert second["status"] == "completed"
    assert pending(client, auth) == []
    all_approvals = client.get("/v1/approvals?status=all", headers=auth).json()
    assert len(all_approvals) == 1


def test_expired_approval_cannot_be_decided(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth)
    send_turn(client, auth, conversation_id, "/shell rm -rf /tmp/x", "a6")
    approval_id = pending(client, auth)[0]["id"]

    async def expire() -> None:
        await client.app.state.db.execute(
            "UPDATE approvals SET expires_at = '2000-01-01T00:00:00.000+00:00' WHERE id = ?",
            (approval_id,),
        )

    client.portal.call(expire)
    assert pending(client, auth) == []
    response = client.post(
        f"/v1/approvals/{approval_id}/decision",
        json={"decision": "allow_once"},
        headers=auth,
    )
    assert response.status_code == 409
