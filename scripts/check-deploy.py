import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import deploy


ROOT = Path(__file__).resolve().parents[1]


class Deployment(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(folder.name)
        for filename in (".env.gateway.example", "docker-compose.yml"):
            shutil.copy(ROOT / filename, filename)

    def test_template_and_repeat(self):
        entries = re.findall(r"^(\w+)=", Path(".env.gateway.example").read_text(), re.M)
        self.assertEqual(len(entries), len(set(entries)))
        self.assertTrue(set(re.findall(r"\$\{(\w+)", Path("docker-compose.yml").read_text())) <= set(entries))
        values = deploy.configure("bot.example.org")
        self.assertEqual(values["PUBLIC_BASE_URL"], "https://bot.example.org")
        self.assertEqual(deploy.ENV.stat().st_mode & 0o777, 0o600)
        before = deploy.ENV.read_bytes()
        self.assertEqual(deploy.ENV, Path(".env.gateway"))
        self.assertEqual(deploy.configure(None), values)
        with self.assertRaises(SystemExit):
            deploy.configure("changed.example.org")
        self.assertEqual(deploy.ENV.read_bytes(), before)

    def test_existing_settings(self):
        original = "OPENAI_API_KEY='$(touch unexpected)'\nMODEL_PROVIDER=keep-this-value\n"
        deploy.ENV.write_text(original)
        values = deploy.configure(":80")
        self.assertEqual(values["PUBLIC_BASE_URL"], "http://127.0.0.1")
        self.assertTrue(deploy.ENV.read_text().startswith(original))
        self.assertFalse(Path("unexpected").exists())

    def test_invalid_settings(self):
        with self.assertRaises(SystemExit):
            deploy.configure("https://example.org/path")
        self.assertFalse(deploy.ENV.exists())
        deploy.ENV.write_text("DOMAIN=:80\nAGENT_UID=0\n")
        with self.assertRaises(SystemExit):
            deploy.configure(None)

    @patch("deploy.subprocess.check_output")
    def test_service_and_data_boundary(self, output):
        values = deploy.configure(":80")
        services = {
            "api": {"environment": values, "user": f"{values['AGENT_UID']}:{values['AGENT_GID']}",
                    "volumes": [{"target": "/data", "source": str(deploy.DATA.resolve())}]},
            "admin": {}, "caddy": {"environment": values},
        }
        output.return_value = json.dumps({"services": services})
        deploy.check_config([], values)
        output.return_value = json.dumps({"services": {**services, "extra": {}}})
        with self.assertRaisesRegex(SystemExit, "服务列表"):
            deploy.check_config([], values)
        services["api"]["volumes"][0]["source"] = "/wrong"
        output.return_value = json.dumps({"services": services})
        with self.assertRaisesRegex(SystemExit, "独立网关数据库"):
            deploy.check_config([], values)

    def test_missing_config_for_existing_database(self):
        Path("data-gateway/db").mkdir(parents=True)
        Path("data-gateway/db/agent.db").touch()
        with self.assertRaises(SystemExit):
            deploy.configure(":80")
        self.assertFalse(deploy.ENV.exists())

    @patch("deploy.subprocess.check_output")
    def test_password_only_on_first_start(self, call):
        password = 'a"b$中文12'
        call.side_effect = [b'{"needs_password":true}', b'{"ok":true,"username":"Default"}',
                            b'{"needs_password":false,"users":1}']
        with patch("sys.stdin", io.StringIO(password + "\n")):
            deploy.setup_admin(["docker", "compose"], deploy.read_password(True))
        self.assertEqual(json.loads(call.call_args.kwargs["input"]), {"password": password})
        self.assertNotIn(password, str(call.call_args.args))
        deploy.setup_admin(["docker", "compose"], None)
        self.assertEqual(call.call_count, 3)

    @patch("deploy.subprocess.run")
    @patch("deploy.shutil.which", return_value=None)
    @patch("deploy.os.geteuid", return_value=1000)
    def test_docker_install_is_opt_in(self, uid, which, run):
        with self.assertRaises(SystemExit):
            deploy.docker_command(False)
        run.assert_not_called()
        run.return_value.returncode = 1
        with patch.object(Path, "exists", return_value=True), \
                patch.object(Path, "read_text", return_value='ID=ubuntu\nVERSION_ID="24.04"'):
            self.assertEqual(deploy.docker_command(True), ["sudo", "docker"])
        commands = [call.args[0] for call in run.call_args_list]
        self.assertIn("docker-compose-v2", commands[1])
        self.assertIn("--no-remove", commands[1])
        self.assertEqual(commands[-1], ["sudo", "docker", "compose", "version"])

    @patch("deploy.time.sleep")
    @patch("deploy.subprocess.run")
    @patch("deploy.subprocess.check_output", return_value="0.0.0.0:443")
    def test_wait_for_caddy_and_reject_error(self, output, run, sleep):
        run.side_effect = [
            subprocess.CompletedProcess([], 0, b'{}\n503', b''),
            subprocess.CompletedProcess([], 0, b'{"status":"ready","gateway_only":true}\n200', b''),
            subprocess.CompletedProcess([], 0, b'<html data-app="admin">\n200 https://bot.example.org/admin/'),
            subprocess.CompletedProcess([], 0, b'{}\n403', b''),
        ]
        deploy.check_entry("bot.example.org", [])
        self.assertIn("bot.example.org:443:127.0.0.1", run.call_args.args[0])
        with self.assertRaisesRegex(SystemExit, "403"):
            deploy.check_entry(":80", [])
        sleep.assert_called_once()

    @patch("deploy.subprocess.check_output")
    @patch("deploy.subprocess.run")
    def test_gateway_checks_published_port_and_mode(self, run, output):
        compose = ["docker", "compose", "-f", "docker-compose.yml"]
        output.return_value = "127.0.0.1:18080\n"
        run.return_value = subprocess.CompletedProcess([], 0, b'{"status":"ready","executor":true}\n200', b'')
        with self.assertRaisesRegex(SystemExit, "模式"):
            deploy.check_entry(":80", compose)
        output.assert_called_once_with([*compose, "port", "caddy", "80"], text=True)
        self.assertEqual(run.call_args.args[0][-1], "http://127.0.0.1:18080/v1/ready")
        ready = subprocess.CompletedProcess([], 0, b'{"status":"ready","gateway_only":true,"executor":null}\n200', b'')
        run.side_effect = [
            ready, subprocess.CompletedProcess([], 0, b'<html data-app="admin">\n200 http://127.0.0.1:18080/admin/'),
            ready, subprocess.CompletedProcess([], 0, b'<html data-app="admin">\n200 https://bot.example.org:18443/admin/'),
        ]
        deploy.check_entry(":80", compose)
        self.assertEqual(run.call_args.args[0][-1], "http://127.0.0.1:18080/")
        output.return_value = "0.0.0.0:18443\n"
        deploy.check_entry("bot.example.org", compose)
        self.assertIn("bot.example.org:18443:127.0.0.1", run.call_args.args[0])
        self.assertEqual(run.call_args_list[-2].args[0][-1], "https://bot.example.org:18443/v1/ready")
        self.assertEqual(run.call_args.args[0][-1], "https://bot.example.org:18443/")

    @patch("deploy.subprocess.run")
    def test_gateway_rejects_workspace_or_wrong_redirect(self, run):
        base = "https://bot.example.org"
        for page, route in (("workspace", "/"), ("workspace", "/admin/"), ("admin", "/login")):
            with self.subTest(page=page, route=route):
                response = f'<html data-app="{page}">\n200 {base}{route}'.encode()
                run.return_value = subprocess.CompletedProcess([], 0, response)
                with self.assertRaisesRegex(SystemExit, "管理后台"):
                    deploy.check_gateway_admin(["curl"], base)

    @patch("deploy.subprocess.check_output")
    def test_failed_setup_stops_before_public_start(self, output):
        args = SimpleNamespace(password_stdin=False, install_docker=False)
        with patch("deploy.docker_command", return_value=["docker"]), patch("deploy.check_config"), \
                patch("deploy.prepare_data"), patch("deploy.read_password", return_value="dummy-password"), \
                patch("deploy.subprocess.run") as run, patch.dict(os.environ):
            output.side_effect = ["", b'{"needs_password":true}', subprocess.CalledProcessError(1, "docker")]
            with self.assertRaises(subprocess.CalledProcessError):
                deploy.deploy(args, {})
            starts = [call.args[0] for call in run.call_args_list if "up" in call.args[0]]
            self.assertEqual(len(starts), 1)
            self.assertEqual(starts[0][-1], "api")


if __name__ == "__main__":
    unittest.main()
