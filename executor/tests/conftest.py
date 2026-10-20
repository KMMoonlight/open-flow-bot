from __future__ import annotations

import os
import tempfile

os.environ["WORKSPACE_DIR"] = tempfile.mkdtemp(prefix="agent-workspace-")
os.environ["FILES_DIR"] = tempfile.mkdtemp(prefix="agent-files-")
os.environ["EXECUTOR_TOKEN"] = "test-token"

import pytest
from executor_app.main import app
from fastapi.testclient import TestClient


@pytest.fixture(scope="session")
def client() -> TestClient:
    with TestClient(app) as test_client:
        yield test_client


@pytest.fixture
def token() -> dict[str, str]:
    return {"X-Executor-Token": "test-token"}
