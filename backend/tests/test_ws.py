from __future__ import annotations

import pytest
from fastapi.testclient import TestClient
from starlette.websockets import WebSocketDisconnect

from tests.conftest import create_conversation, send_turn


def test_websocket_replays_events(client: TestClient, auth: dict[str, str]) -> None:
    token = auth["Authorization"].split(" ", 1)[1]
    conversation_id = create_conversation(client, auth)
    send_turn(client, auth, conversation_id, "hello", "w1")

    with client.websocket_connect("/v1/stream") as websocket:
        websocket.send_json({"type": "hello", "token": token, "since_seq": 0})
        hello = websocket.receive_json()
        assert hello["type"] == "hello"
        events: list[str] = []
        for _ in range(30):
            message = websocket.receive_json()
            if message.get("type") == "event":
                events.append(message["event"])
                if message["event"] == "turn.completed":
                    break
        assert "turn.completed" in events
        assert "message.created" in events


def test_websocket_rejects_bad_token(client: TestClient) -> None:
    with client.websocket_connect("/v1/stream") as websocket:
        websocket.send_json({"type": "hello", "token": "bad", "since_seq": 0})
        with pytest.raises(WebSocketDisconnect) as exc:
            websocket.receive_json()
        assert exc.value.code == 4401
