from __future__ import annotations

from fastapi.testclient import TestClient

from tests.conftest import create_conversation, send_turn


def test_text_turn(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth)
    turn = send_turn(client, auth, conversation_id, "hello", "m1")
    assert turn["status"] == "completed"

    messages = client.get(
        f"/v1/conversations/{conversation_id}/messages", headers=auth
    ).json()["messages"]
    assert [m["role"] for m in messages] == ["user", "assistant"]
    assert messages[0]["content"] == "hello"
    assert "收到" in messages[1]["content"]


def test_idempotent_turn(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth)
    first = send_turn(client, auth, conversation_id, "hello", "same-id")
    second = send_turn(client, auth, conversation_id, "hello", "same-id")
    assert first["id"] == second["id"]

    messages = client.get(
        f"/v1/conversations/{conversation_id}/messages", headers=auth
    ).json()["messages"]
    assert len([m for m in messages if m["role"] == "user"]) == 1


def test_conversation_list_and_title(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth, title="New conversation")
    send_turn(client, auth, conversation_id, "plan my week", "m2")
    conversations = client.get("/v1/conversations", headers=auth).json()
    assert conversations[0]["title"] == "plan my week"
    assert conversations[0]["last_message"]


def test_messages_pagination(client: TestClient, auth: dict[str, str]) -> None:
    conversation_id = create_conversation(client, auth)
    send_turn(client, auth, conversation_id, "one", "m3")
    send_turn(client, auth, conversation_id, "two", "m4")
    page = client.get(
        f"/v1/conversations/{conversation_id}/messages?limit=2", headers=auth
    ).json()
    assert len(page["messages"]) == 2
    assert page["last_seq"] == 2
    next_page = client.get(
        f"/v1/conversations/{conversation_id}/messages?after_seq={page['last_seq']}",
        headers=auth,
    ).json()
    assert len(next_page["messages"]) == 2


def test_unknown_conversation(client: TestClient, auth: dict[str, str]) -> None:
    response = client.post(
        "/v1/conversations/nope/turns",
        json={"text": "hi", "client_msg_id": "x"},
        headers=auth,
    )
    assert response.status_code == 404
