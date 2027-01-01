import argparse
import fcntl
import getpass
import ipaddress
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
from urllib.parse import urlsplit

GATEWAY = False
ENV = Path(".env")
DATA = Path("data-rs")
TOKENS = ("EXECUTOR_TOKEN", "BROWSER_TOKEN", "SEARXNG_SECRET")
FIELDS = ("DOMAIN", "PUBLIC_BASE_URL", "AGENT_UID", "AGENT_GID", *TOKENS)
EXAMPLES = {"change-me", "change-me-to-a-long-random-string", "change-me-to-another-long-random-string"}


def fail(message):
    raise SystemExit(message)


def configure(domain):
    if ENV.is_symlink():
        fail(f"请在部署目录使用普通 {ENV} 文件。")
    if not ENV.exists() and (DATA / "db/agent.db").exists():
        fail(f"已有数据库，请先恢复原 {ENV} 和凭证密钥。")
    source = ENV if ENV.exists() else Path(".env.gateway.example" if GATEWAY else ".env.example")
    lines = source.read_text(encoding="utf-8").splitlines(keepends=True)
    values, positions = {}, {}
    for index, line in enumerate(lines):
        match = re.match(r"^\s*(?:export\s+)?(\w+)\s*=(.*)$", line)
        if not match or match[1] not in FIELDS:
            continue
        key, raw = match.groups()
        if key in positions:
            fail(f"{ENV} 中的 {key} 重复，请保留一项。")
        positions[key] = index
        value = re.split(r"\s+#", raw, 1)[0].strip()
        if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
            value = value[1:-1]
        values[key] = value

    previous = values.copy()
    saved = values.get("DOMAIN")
    if saved and (saved != "agent.example.com" or not any(values.get(k) in EXAMPLES for k in TOKENS)):
        if domain and domain != saved:
            fail(f"域名与已有配置不同，请同时核对 {ENV} 中的 DOMAIN 和 PUBLIC_BASE_URL。")
        domain = saved
    if not domain:
        if not sys.stdin.isatty():
            fail("请用 --domain 指定域名，内网 HTTP 可用 --domain :80。")
        domain = input("请输入访问域名（如 bot.example.org，内网 HTTP 输入 :80） ").strip()
    label = r"[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?"
    if domain != ":80" and (len(domain) > 253 or not re.fullmatch(rf"{label}(\.{label})*", domain)):
        fail("请填写域名（省略协议和路径）或 :80。")
    values["DOMAIN"] = domain
    if not values.get("PUBLIC_BASE_URL") or values["PUBLIC_BASE_URL"] == "https://agent.example.com":
        values["PUBLIC_BASE_URL"] = "http://127.0.0.1" if domain == ":80" else "https://" + domain
    url = urlsplit(values["PUBLIC_BASE_URL"])
    if (url.scheme not in ("http", "https") or not url.hostname or url.username is not None
            or url.path.strip("/") or url.query or url.fragment or any(c.isspace() for c in url.netloc)):
        fail("PUBLIC_BASE_URL 应为完整的 HTTP 或 HTTPS 站点地址。")
    for key, default in (("AGENT_UID", os.getuid()), ("AGENT_GID", os.getgid())):
        if not values.get(key):
            values[key] = str(default or 1000)
        if not re.fullmatch("[1-9][0-9]{0,9}", values[key]) or int(values[key]) >= 4294967295:
            fail(f"请为 {key} 设置非 root 用户或组的数字 ID。")
    for key in TOKENS:
        if not values.get(key) or values[key] in EXAMPLES:
            values[key] = secrets.token_hex(32)
    if len({values[key] for key in TOKENS}) != len(TOKENS):
        fail("请为执行器、浏览器和搜索服务分别设置独立的密钥。")

    if not ENV.exists() or previous != values:
        if lines and not lines[-1].endswith("\n"):
            lines[-1] += "\n"
        for key in FIELDS:
            if values[key] == previous.get(key):
                continue
            line = f"{key}={values[key]}\n"
            if key in positions:
                lines[positions[key]] = line
            else:
                lines.append(line)
        out = tempfile.NamedTemporaryFile("w", dir=".", encoding="utf-8", delete=False)
        try:
            with out:
                out.writelines(lines)
            os.replace(out.name, ENV)
        finally:
            Path(out.name).unlink(missing_ok=True)
        print(f"已写入 {ENV}，保留已有配置。")
    else:
        print(f"沿用已有 {ENV}。")
    ENV.chmod(0o600)
    return values


def prepare_data(values):
    owner = int(values["AGENT_UID"]), int(values["AGENT_GID"])
    subdirs = "db files" if GATEWAY else "db files workspace snapshots memory skills plugins logs backups"
    folders = [DATA] + [DATA / name for name in subdirs.split()]
    for path in folders:
        if path.is_symlink():
            fail(f"请检查 {path}，数据目录不能是符号链接。")
        if not path.exists():
            path.mkdir(mode=0o700)
            if os.geteuid() == 0 or (path.stat().st_gid != owner[1] and owner == (os.getuid(), os.getgid())):
                os.chown(path, *owner)
        stat = path.stat()
        if (stat.st_uid, stat.st_gid) != owner or not path.is_dir() or stat.st_mode & 0o700 != 0o700:
            fail(f"请检查 {path}，目录属主应为 {owner[0]}:{owner[1]} 且有读写和进入权限。")


def docker_command(install):
    sudo = ["sudo"] if os.geteuid() else []
    if not shutil.which("docker"):
        if not install:
            fail("需要 Docker 和 Compose。全新 Ubuntu 24.04 可追加 --install-docker。")
        release = Path("/etc/os-release")
        system = release.read_text().splitlines() if release.exists() else []
        if "ID=ubuntu" not in system or 'VERSION_ID="24.04"' not in system:
            fail("自动安装仅支持 Ubuntu 24.04，其他系统请先安装 Docker 和 Compose。")
        subprocess.run([*sudo, "apt-get", "update"], check=True)
        subprocess.run([*sudo, "apt-get", "install", "-y", "--no-remove", "docker.io",
                        "docker-compose-v2", "docker-buildx", "curl"], check=True)
        subprocess.run([*sudo, "systemctl", "enable", "--now", "docker"], check=True)
    engine = ["docker"]
    if subprocess.run(["docker", "info"], capture_output=True).returncode:
        if not install or not sudo:
            fail("无法连接 Docker，请用 docker info 检查服务和当前账号权限。")
        engine = [*sudo, "docker"]
        subprocess.run([*engine, "info"], stdout=subprocess.DEVNULL, check=True)
    subprocess.run([*engine, "compose", "version"], check=True)
    return engine


def read_password(from_stdin):
    if from_stdin:
        if sys.stdin.isatty():
            fail("请通过管道提供密码，交互输入请省略 --password-stdin。")
        password = sys.stdin.readline().rstrip("\r\n")
    elif sys.stdin.isatty():
        password = getpass.getpass("设置管理员密码（8–200 位） ")
        if password != getpass.getpass("再次输入管理员密码 "):
            fail("两次密码不一致，请重新运行部署脚本。")
    else:
        fail("请在终端初始化管理员，或用 --password-stdin 从标准输入读取密码。")
    if not 8 <= len(password) <= 200:
        fail("管理员密码需为 8–200 位，请重新运行部署脚本。")
    return password


def setup_admin(compose, password):
    request = [*compose, "exec", "-T", "api", "curl", "-fsS", "--max-time", "15"]
    api = "http://127.0.0.1:8080/v1"
    status = json.loads(subprocess.check_output([*request, api + "/setup/status"], stdin=subprocess.DEVNULL))
    if status.get("needs_password") is False and status.get("users", 0) > 0:
        print("管理员已初始化，继续使用原密码。")
        return
    if status.get("needs_password") is not True:
        fail("无法确定管理员初始化状态，请检查 API 和数据库。")
    payload = json.dumps({"password": password or read_password(False)}).encode()
    response = subprocess.check_output([*request, "-H", "Content-Type: application/json",
                                        "--data-binary", "@-", api + "/auth/password/setup"], input=payload)
    result = json.loads(response)
    if result.get("ok") is not True:
        fail("管理员初始化失败，请检查 API 后重新运行。")
    print("管理员已初始化，用户名为", result["username"])


def check_config(compose, values):
    config = json.loads(subprocess.check_output([*compose, "config", "--format", "json"]))["services"]
    api = config["api"]["environment"]
    expected = f"{values['AGENT_UID']}:{values['AGENT_GID']}"
    if GATEWAY:
        if set(config) != {"api", "admin", "caddy"} or api.get("WENCY_SERVER_MODE") != "gateway":
            fail("请检查网关部署模式与服务列表。")
        data = [v["source"] for v in config["api"]["volumes"] if v["target"] == "/data"]
        if data != [str(DATA.resolve())] or api.get("DATABASE_URL"):
            fail("请使用本部署目录的独立网关数据库。")
    if any(config[name]["user"] != expected for name in (("api",) if GATEWAY else ("api", "executor"))):
        fail(f"请检查 Compose 中的运行用户与 {ENV}。")
    if (config["caddy"]["environment"]["DOMAIN"] != values["DOMAIN"]
            or api.get("PUBLIC_BASE_URL") != values["PUBLIC_BASE_URL"]):
        fail(f"请检查 Compose 中的域名和公开地址与 {ENV} 是否一致。")
    if GATEWAY:
        return "gateway"
    executor = config["executor"]["environment"]
    tokens = (executor["EXECUTOR_TOKEN"], executor["BROWSER_TOKEN"], config["searxng"]["environment"]["SEARXNG_SECRET"])
    if (len(set(tokens)) != 3 or any(not token or token in EXAMPLES for token in tokens)
            or tokens[0] != api["EXECUTOR_TOKEN"]
            or ("browser" in config and tokens[1] != config["browser"]["environment"]["BROWSER_TOKEN"])):
        fail("请检查 Compose 中的三组服务密钥及其引用。")
    return executor["SANDBOX_MODE"].strip().lower()


def check_gateway_admin(probe, base):
    result = subprocess.run([*probe, "-L", "--max-redirs", "1", "-w", "\n%{http_code} %{url_effective}",
                             base + "/"], capture_output=True)
    body, _, destination = result.stdout.rpartition(b"\n")
    if result.returncode or destination != f"200 {base}/admin/".encode() or b'data-app="admin"' not in body:
        fail("网关首页应进入 /admin/ 管理后台，请检查管理前端镜像和反向代理。")


def check_entry(domain, compose=None):
    probe = ["curl", "-sS", "--noproxy", "*", "--max-time", "10"]
    target = 80 if domain == ":80" else 443
    host, port = "127.0.0.1", target
    if GATEWAY:
        published = subprocess.check_output([*compose, "port", "caddy", str(target)], text=True)
        address, _, number = published.strip().rpartition(":")
        if not number.isdecimal() or not 0 < int(number) <= 65535:
            fail("请检查网关的 Caddy 端口映射。")
        ip = ipaddress.ip_address(address.strip("[]"))
        if ip.is_unspecified:
            ip = ipaddress.ip_address("127.0.0.1" if ip.version == 4 else "::1")
        host = f"[{ip}]" if ip.version == 6 else str(ip)
        port = int(number)
    base = "http://" + host
    if domain != ":80":
        base = "https://" + domain
        probe.extend(["--resolve", f"{domain}:{port}:{host}"])
    if port != target:
        base += f":{port}"
    print("正在通过本机 Caddy 检查", base + "/v1/ready")
    deadline = time.monotonic() + 120
    delay = 1
    while True:
        result = subprocess.run([*probe, "-w", "\n%{http_code}", base + "/v1/ready"], capture_output=True)
        body, _, status = result.stdout.rpartition(b"\n")
        if result.returncode == 0 and status == b"200":
            ready = json.loads(body)
            if (ready.get("gateway_only") is True) != GATEWAY:
                fail("入口返回的运行模式与预期不符，请检查 Caddy 端口和部署项目。")
            if ready.get("status") == "ready":
                if GATEWAY:
                    check_gateway_admin(probe, base)
                return
            fail("入口尚未就绪，请检查网关 API 日志。" if GATEWAY else "入口尚未就绪，请检查 docker compose logs api executor browser。")
        starting = result.returncode in (7, 35) or status in (b"502", b"503", b"504")
        if not starting or time.monotonic() >= deadline:
            reason = result.stderr.decode(errors="replace").strip() or f"HTTP {status.decode()}"
            fail(f"{reason}，请核对域名、端口和 docker compose logs caddy admin api。")
        time.sleep(delay)
        delay = min(delay * 2, 8)


def deploy(args, values):
    compose_file = Path("docker-compose.gateway.yml" if GATEWAY else "docker-compose.yml")
    for key in re.findall(r"\$\{(\w+)", compose_file.read_text()):
        os.environ.pop(key, None)
    password = read_password(True) if args.password_stdin else None
    engine = docker_command(args.install_docker)
    if not shutil.which("curl"):
        fail("请先安装 curl，用于验证访问入口。")
    compose = [*engine, "compose", "--env-file", str(ENV)]
    if GATEWAY:
        compose += ["-f", str(compose_file)]
    sandbox = check_config(compose, values)
    ids = subprocess.check_output([*compose, "ps", "-aq"], text=True).split()
    if ids:
        label = '{{ index .Config.Labels "com.docker.compose.project.working_dir" }}'
        roots = subprocess.check_output([*engine, "inspect", "--format", label, *ids], text=True)
        if any(Path(root).resolve() != Path.cwd() for root in roots.splitlines()):
            fail("已有同名 Compose 项目在其他目录运行，请在原部署目录更新。")
    prepare_data(values)
    if not password and not (DATA / "db/agent.db").exists():
        password = read_password(False)
    if sandbox in ("auto", "bwrap", "bubblewrap"):
        print("正在检查执行器沙箱…")
        subprocess.run(["bash", "scripts/verify-sandbox.sh"], check=True,
                       env={**os.environ, "WENCY_DOCKER_SUDO": str(int(engine[0] == "sudo"))})
    print("正在构建服务并启动内部 API…")
    subprocess.run([*compose, "--parallel", "1", "build"], check=True)
    up = [*compose, "up", "-d", "--no-build", "--wait", "--wait-timeout", "180"]
    subprocess.run([*up, "api"], check=True)
    setup_admin(compose, password)
    subprocess.run([*up], check=True)
    subprocess.run([*compose, "ps"], check=True)
    check_entry(values["DOMAIN"], compose)
    public = values["PUBLIC_BASE_URL"].rstrip("/")
    print(f"本机入口检查通过。\n管理后台 {public}/admin/\n桌面客户端服务器地址 {public}")
    print("首次使用请在管理后台「模型」页点击「添加供应商」。选中供应商后，点击下方模型行的星标可设置当前账号的默认模型。")


def main():
    parser = argparse.ArgumentParser(
        prog="bash scripts/deploy.sh",
        description="部署 open flow bot。远程执行时将 --remote user@server 放在第一个参数，目标目录为 ~/wency-bot。",
        allow_abbrev=False,
    )
    parser.add_argument("--domain", help="访问域名，内网 HTTP 使用 :80")
    parser.add_argument("--init-only", action="store_true", help="仅生成或补齐当前部署的配置文件")
    parser.add_argument("--install-docker", action="store_true", help="在全新 Ubuntu 24.04 安装 Docker，必要时用 sudo 运行 Docker")
    parser.add_argument("--password-stdin", action="store_true", help="首次初始化时从标准输入读取一行管理员密码")
    global GATEWAY, ENV, DATA, TOKENS, FIELDS
    parser.add_argument("--gateway", action="store_true", help="独立部署桌面模型网关与共享群服务")
    args = parser.parse_args()
    if args.gateway:
        GATEWAY = True
        ENV = Path(".env.gateway")
        DATA = Path("data-gateway")
        TOKENS = ()
        FIELDS = ("DOMAIN", "PUBLIC_BASE_URL", "AGENT_UID", "AGENT_GID")
    lock = os.open(".", os.O_RDONLY)
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        values = configure(args.domain)
        if not args.init_only:
            deploy(args, values)
    finally:
        os.close(lock)


if __name__ == "__main__":
    try:
        main()
    except (EOFError, KeyboardInterrupt):
        fail("部署已中断，可重新运行脚本继续。")
    except BlockingIOError:
        fail("此目录正在部署，请等待当前任务结束。")
    except subprocess.CalledProcessError as error:
        fail(f"{error.cmd[0]} 执行失败（退出码 {error.returncode}），请检查上方输出和 docker compose logs --tail 80。")
    except (OSError, ValueError, KeyError) as error:
        fail(f"部署未完成，{error}")
