import json
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen
from uuid import uuid4

API = "http://127.0.0.1:8080/v1"
EXECUTOR = "http://127.0.0.1:8090"
calls = []
token = None

class Model(BaseHTTPRequestHandler):
    def do_POST(self):
        if self.path != "/v1/chat/completions":
            self.send_error(404)
            return
        calls.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        choices = [dict(index=0, delta={"content": "ready"}, finish_reason="stop")]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(b"data: " + json.dumps(dict(choices=choices)).encode() + b"\n\ndata: [DONE]\n\n")

def request(path, data=None, method=None, expected=None, executor=False):
    headers = {"Content-Type": "application/json"}
    if executor:
        headers["X-Executor-Token"] = "fixture"
    elif token:
        headers["Authorization"] = "Bearer " + token
    url = (EXECUTOR if executor else API) + path
    body = json.dumps(data).encode() if data is not None else None
    try:
        with urlopen(Request(url, body, headers, method=method), timeout=20) as res:
            assert expected is None, (path, "expected", expected, res.status)
            return json.loads(res.read() or b"null")
    except HTTPError as error:
        if expected != error.code:
            raise AssertionError((path, error.code, error.read(512))) from error

def until(call, ready):
    deadline = time.monotonic() + 25
    while time.monotonic() < deadline:
        result = call()
        if ready(result):
            return result
        time.sleep(.1)
    raise TimeoutError("Service or operation timed out")

def services():
    try:
        request("/setup/status")
        return request("/health", executor=True)
    except URLError:
        return None

def shell(command):
    body = dict(scope=user, command=command, snapshot=False)
    result = request("/exec", body, executor=True)
    assert result["exit_code"] == 0, result
    return result["stdout"]

def task(conversation, text):
    body = dict(text=text, client_msg_id=uuid4().hex)
    key = request("/conversations/" + conversation + "/turns", body)["id"]
    url = "/turns/" + key
    result = until(lambda: request(url), lambda r: r["status"] in ("completed", "failed"))
    assert result["status"] == "completed", result["status"]
    return url + "/workbench"

def act(action, *, expected=None, **body):
    return request(panel, dict(action=action, **body), expected=expected)

def workspace():
    return request(panel)["workspace"]

def start(kind, **body):
    return act(kind, revision=workspace()["revision"], **body)["session"]["id"]

def session(key, status):
    return until(lambda: act("status", session_id=key)["session"], status)

with HTTPServer(("127.0.0.1", 8001), Model) as service:
    threading.Thread(target=service.serve_forever, daemon=True).start()
    health = until(services, bool)
    assert health["local_sandbox"] == "bwrap" and not health["sandbox_network"]
    password = str(uuid4())
    name = request("/auth/password/setup", dict(password=password))["username"]
    account = request("/auth/login", dict(username=name, password=password))
    token, user = account["token"], account["user_id"]
    bot = request("/bots", dict(name="Developer"))["id"]
    request("/bots/" + bot + "/settings", dict(
        model_provider="openai", model="dev",
        allowed_tools=["shell", "read_file", "write_file"], disabled_tools=[]), method="PUT")
    conversation = request("/conversations", dict(bot_id=bot, title="D6"))["id"]
    source = "src/sample.txt"
    shell("git init -q -b main && mkdir src && echo first > src/sample.txt && "
          "echo '<h1>Sample</h1>' > index.html && git add -- src/sample.txt index.html && "
          "git -c user.name=Fixture -c user.email=fixture@example.org commit -q -m base")
    panel = task(conversation, "Check the sample")
    main = workspace()
    assert main["branch"] == "main" and main["location"] == "executor" and main["account"] == "fixture"
    tree = act("fork", revision=main["revision"])["tree"]
    assert tree["base"] == main["head"]
    initial = workspace()["revision"]
    act("save", revision=initial, path=source, text="good-branch-only\n")
    act("save", revision=initial, path=source, text="stale", expected=409)
    assert shell("cat src/sample.txt") == "first\n"
    child = task(tree["conversation_id"], "@" + source)
    assert request(child)["directory"] == tree["directory"]
    assert "good-branch-only" in json.dumps(calls[-1]["messages"])
    print("PASS: separate API and executor filesystems, branch, stale write, task file reference")

    check = session(start("check"), lambda r: r["status"] != "running")
    assert check["exit_code"] == 0 and check["stdout"] == "checked", check
    terminal = session(start("terminal", text="cat src/sample.txt"), lambda r: r["status"] != "running")
    assert terminal["exit_code"] == 0 and "good-branch-only" in terminal["stdout"]
    cli = start("cli")
    session(cli, lambda r: "git version" in r["stdout"])
    act("input", session_id=cli, text="cli-input\n")
    session(cli, lambda r: "cli-input" in r["stdout"])
    assert act("stop", session_id=cli)["session"]["status"] == "killed"
    preview = start("preview", path="index.html")
    assert act("status", session_id=preview)["html"] == "<h1>Sample</h1>\n"
    act("stop", session_id=preview)
    print("PASS: project test, terminal, Git CLI input and stop, static preview via API")

    edited = workspace()
    version = edited["revision"]
    assert "+good-branch-only" in edited["patch"]
    commit = dict(revision=version, paths=[source], text="Sample change")
    act("commit", **commit, expected=409)
    saved = act("commit", **commit, confirm=version)["commit"]
    clean = workspace()
    assert clean["head"] == saved and not clean["dirty"]
    act("merge", revision=clean["revision"], confirm=version, expected=409)
    act("merge", revision=clean["revision"], confirm=clean["revision"])
    assert shell("git rev-parse HEAD").strip() == saved
    assert shell("cat src/sample.txt") == "good-branch-only\n"
    print("PASS: selective commit, confirmation bound to revision, fast-forward and final content")
