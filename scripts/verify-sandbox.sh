#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
image="wency-executor-check:local"
engine=(docker)
if [[ ${WENCY_DOCKER_SUDO:-0} == 1 ]]; then engine=(sudo docker); fi
"${engine[@]}" build -f backend-rs/Dockerfile.executor -t "$image" backend-rs
sandbox_options=(--security-opt seccomp=unconfined)
if [[ ${WENCY_TEST_APPARMOR:-} == open-flow-ci ]]; then
  sandbox_options+=(--security-opt apparmor=open-flow-ci)
fi
"${engine[@]}" run --rm -i --network none --cap-drop ALL \
  --security-opt no-new-privileges:true "${sandbox_options[@]}" \
  -e SANDBOX_MODE=bwrap -e SANDBOX_NETWORK=0 -e EXECUTOR_TOKEN=fixture \
  -e EXEC_USER_JOBS=1 -e EXEC_WALL_SECONDS=5 -e EXEC_USER_STORAGE_BYTES=1048576 \
  -e EXEC_CPU_SECONDS=2 -e EXEC_MEMORY_MB=96 \
  -e SNAPSHOTS_DIR=/tmp/checkpoints --entrypoint python3 "$image" - <<'PY'
import json, pathlib, subprocess, time, urllib.error, urllib.request

base = "http://127.0.0.1:8090"
def run(scope, command):
    body = json.dumps(dict(scope=scope, command=command, snapshot=False)).encode()
    req = urllib.request.Request(base + "/exec", body, {
        "X-Executor-Token": "fixture", "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=10) as response:
        result = json.load(response)
    assert result["exit_code"] == 0, result
    return result["stdout"]

with subprocess.Popen(["/usr/local/bin/executor"]) as executor:
    try:
        for attempt in range(50):
            if executor.poll() is not None:
                raise RuntimeError("executor startup failed")
            try:
                with urllib.request.urlopen(base + "/health", timeout=1) as response:
                    health = json.load(response)
                    assert health["local_sandbox"] == "bwrap"
                    assert health["sandbox_network"] is False
                    assert health["sandbox_proc"] in ("isolated", "empty")
                break
            except OSError:
                time.sleep(.1)
        else:
            raise RuntimeError("executor did not become ready")
        if health["sandbox_proc"] == "empty":
            run("alice", "test -d /proc && test ! -e /proc/self && test ! -e /proc/1")
        else:
            run("alice", 'test -r /proc/self/status && test "$(cat /proc/1/comm)" != executor')
        run("tools", "git init -q && git status --porcelain && python3 --version && jq --version && rg --version")
        print("PASS: Bubblewrap /proc mode", health["sandbox_proc"], "and in-sandbox command tools")
        for name in ("alice", "bob"):
            run(name, f"printf {name} > note && printf {name} > /files/upload")
        for name in ("alice", "bob"):
            assert run(name, "cat note /files/upload") == name * 2
            run(name, 'test -z "${EXECUTOR_TOKEN:-}" && test ! -e /snapshots && test ! -e /tmp/checkpoints && test ! -e /workspace/alice && test ! -e /files/bob')
            assert pathlib.Path("/workspace", name, "note").read_text() == name
        run("alice", "if echo > /dev/tcp/127.0.0.1/8090; then exit 1; fi")
        run("alice", """python3 -c 'import resource as r
for kind, cap in [(r.RLIMIT_AS, 96*1024**2), (r.RLIMIT_CPU, 2), (r.RLIMIT_FSIZE, 1024**2)]:
    assert r.getrlimit(kind) == (cap, cap)
'""")
        print("PASS: scoped mounts, environment, private network and kernel limits")
        def check(endpoint, data):
            request = urllib.request.Request(base + endpoint, json.dumps(data).encode(), {
                "X-Executor-Token": "fixture", "Content-Type": "application/json"})
            with urllib.request.urlopen(request, timeout=10) as response:
                return json.load(response)
        def rejected(endpoint, data, status):
            try:
                check(endpoint, data)
            except urllib.error.HTTPError as error:
                assert error.code == status, (endpoint, error.code)
            else:
                raise AssertionError(f"expected {status} for {endpoint}")

        task = dict(scope="alice", command="sleep 15", snapshot=False)
        child = check("/process/start", {**task, "scope":"alice/.worktrees/check"})
        assert check("/resources",dict(scope="alice",action="status"))["active"] == 1
        rejected("/process/start", task, 400)
        rejected("/process/status", dict(scope="bob", id=child["id"]), 404)
        assert run("bob", "cat note") == "bob"
        report = check("/resources",dict(scope="alice",action="suspend"))
        assert report["signalled"] == 1 and report["active"] == 0 and report["suspended"]
        rejected("/process/start", task, 400)
        assert not check("/resources",dict(scope="alice",action="resume"))["suspended"]
        assert run("alice", "cat note") == "alice"
        rejected("/write", dict(scope="alice", path="large", content="a"*1048576), 413)
        proc = check("/process/start", task)
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            state = check("/process/status", dict(scope="alice", id=proc["id"]))
            if state["status"] != "running":
                break
            time.sleep(.1)
        assert state["status"] == "time_limit", state
        assert check("/resources",dict(scope="alice",action="status"))["active"] == 0
        print("PASS: worktree quotas, suspension, restart, storage, time limit and process cleanup")
    finally:
        executor.terminate()
PY
