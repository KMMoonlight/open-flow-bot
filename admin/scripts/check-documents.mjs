import assert from "node:assert/strict";
import { once } from "node:events";
import { execFileSync, spawn } from "node:child_process";
import { createServer, request as forward } from "node:http";
import { mkdtemp, readFile, readdir, rename, writeFile, mkdir, rm } from "node:fs/promises";
import { randomUUID } from "node:crypto";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fixture, button, field, capture, until } from "./upgrade-fixture.mjs";

const host = "127.0.0.1",
  mac = process.platform === "darwin";
const home = await mkdtemp(join(tmpdir(), "wency-dav-"));
const account = "Alpha",
  secret = randomUUID();
const storage = join(home, "storage"),
  folder = join(storage, "desk");
const auth = join(home, "passwords"),
  conf = join(home, "httpd.conf");
const mods = mac ? "/usr/libexec/apache2" : "/usr/lib/apache2/modules";
const bin = mac ? "/usr/sbin/httpd" : "/usr/sbin/apache2";
const modules = [
  "mpm_prefork",
  "authn_core",
  "authn_file",
  "authz_core",
  "authz_user",
  "auth_basic",
  "dav",
  "dav_fs",
  ...(mac ? ["unixd", "log_config"] : []),
];
const port = async () => {
  const s = createServer().listen(0, host);
  await once(s, "listening");
  const n = s.address().port;
  await new Promise((done) => s.close(done));
  return n;
};
const actual = await port();
let writes = 0,
  uncertain = false,
  expired = false,
  refuse = false;
const proxy = createServer((req, res) => {
  if (expired && req.method === "PROPFIND") {
    res.writeHead(403).end();
    return;
  }
  if (req.method === "PUT") {
    writes++;
    if (refuse) {
      res.writeHead(403).end();
      return;
    }
  }
  if (uncertain && req.method === "GET") {
    res.writeHead(502).end();
    return;
  }
  const remote = forward({ host, port: actual, method: req.method, path: req.url, headers: req.headers }, (reply) => {
    res.writeHead(reply.statusCode, reply.headers);
    reply.pipe(res);
  });
  remote.on("error", () => res.destroy());
  req.pipe(remote);
});
let server;
try {
  await mkdir(folder, { recursive: true });
  await writeFile(join(folder, "input.md"), "# 隔离目录里的原文");
  const longText = "云".repeat(1199) + "📄文档末尾";
  await writeFile(join(folder, "long.md"), longText);
  execFileSync("htpasswd", ["-ci", auth, account], { input: secret + "\n", stdio: ["pipe", "ignore", "pipe"] });
  await writeFile(
    conf,
    `ServerRoot "${home}"
ServerName localhost
Listen ${host}:${actual}
PidFile "${home}/dav.pid"
ErrorLog "${home}/dav.log"
${modules.map((m) => "LoadModule " + m + "_module " + mods + "/mod_" + m + ".so").join("\n")}
DavLockDB "${home}/locks"
DocumentRoot "${storage}"
<Directory "${storage}">
  Dav On
  AllowOverride None
  AuthType Basic
  AuthName "Private documents"
  AuthUserFile "${auth}"
  Require valid-user
</Directory>
`
  );
  server = spawn(bin, ["-X", "-f", conf], { stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  server.stderr.on("data", (b) => {
    log += b;
  });
  await until(async () => {
    if (server.exitCode !== null) throw Error(log + (await readFile(join(home, "dav.log"), "utf8").catch(() => "")));
    return (await fetch("http://" + host + ":" + actual + "/desk/input.md").catch(() => null))?.status === 401;
  }, "isolated Apache DAV");
  proxy.listen(0, host);
  await once(proxy, "listening");
  const root = "http://" + host + ":" + proxy.address().port + "/";
  console.log("PASS UX11.0 authenticated Apache DAV collection on loopback");
  const engine = {
    features: ["webdav_documents", "report_delivery"],
    apiEnv: () => ({ WENCY_WEBDAV_ROOT: root }),
    releaseAll() {},
    async onRequest() {
      return false;
    },
  };
  await fixture(
    async (ctx) => {
      const { request, alice, bob, page, conversation, dev, upload } = ctx;
      const path = "/reports/connections";
      const link = { action: "connect", scope: "desk", bot_id: dev.id, kind: "webdav", account, token: secret };
      await request(path, { ...link, scope: "../bad" }, { status: 400 });
      await request(path, { ...link, token: "invalid" }, { status: 403 });
      const c = await conversation("文档登记");
      const pc = await page(c, false, true, alice, { width: 1366, height: 768 });
      await button(pc, "添加与工具").click();
      await button(pc, "云端文档").click();
      const connect = pc.getByRole("region", { name: "读取云端文档" });
      await field(connect, "文档目录").fill("还在编辑");
      await button(connect, "取消").click();
      assert.equal(await field(connect, "文档目录").count(), 0);
      await button(connect, "连接文档目录").click();
      assert.equal(await field(connect, "文档目录").inputValue(), "");
      await field(pc, "文档目录").fill("desk");
      await field(pc, "服务账号").fill(account);
      await pc.getByLabel("应用密码", { exact: true }).fill(secret);
      await button(pc, "连接文档目录").click();
      const shortened = connect.getByText("仅预览开头，加入草稿时包含全部已读取内容。", { exact: true });
      await field(pc, "文件名").fill("long.md");
      await button(pc, "读取预览").click();
      await shortened.waitFor();
      assert.equal(await connect.locator("pre").innerText(), "云".repeat(1199));
      await field(pc, "文件名").fill("input.md");
      assert.equal(await shortened.count(), 0);
      await button(pc, "读取预览").click();
      await pc.getByText("# 隔离目录里的原文").first().waitFor();
      assert.equal(await shortened.count(), 0);
      await capture(ctx, pc, "ux11-source");
      await field(pc, "文件名").fill("long.md");
      await button(pc, "读取预览").click();
      await shortened.waitFor();
      const uploaded = pc.waitForResponse(r => r.request().method() === "POST" && r.url().endsWith("/v1/files"));
      await button(pc, "添加到草稿").click();
      const attachment = await (await uploaded).json();
      assert.equal((await request("/files/" + attachment.id + "/text")).text, longText);
      await field(pc, "消息内容").fill("请准备一个摘要");
      await button(pc, "发送").click();
      await pc
        .getByLabel("对话消息")
        .getByText(/完成 请准备一个摘要/)
        .first()
        .waitFor();
      const reports = () => request("/reports");
      const info = await reports();
      const dest = info.links.find((l) => l.kind === "webdav");
      assert.equal(dest.account, account);
      const services = await page("/connections?type=reports", false, false, alice, { width: 1366, height: 768 });
      const details = services.getByText("连接详情", { exact: true });
      await details.waitFor();
      const verified = services.getByText(/已核对账号和文档目录/);
      assert.equal(await verified.isVisible(), false);
      await details.click();
      await verified.waitFor();
      await details.click();
      await button(services, "测试连接").click();
      await verified.waitFor();
      await services.reload();
      await details.waitFor();
      assert.equal(await verified.isVisible(), false);
      await services.close();
      assert.equal(JSON.stringify(info).includes(secret), false);
      const read = { link: dest.id, revision: dest.revision, file: "input.md" };
      await request("/documents/read", read, { ...bob, status: 404 });
      await request("/documents/read", { ...read, file: "%2e%2e" }, { status: 400 });
      assert.equal(writes, 0);
      console.log(
        "PASS UX11.1 user-connected WebDAV source → preview → chat, rejected credentials, account and path isolation"
      );
      const f = await upload("invoice.txt", "Same bytes in the ZIP");
      await button(pc, "更多成果操作").last().click();
      await button(pc, "发送文档").click();
      await field(pc, "文档正文").fill("准备交付的合同摘要");
      await pc.route("**/v1/files", async route => {
        const response = await route.fetch();
        const files = await response.json();
        const duplicates = ["2026-01-01", "2026-01-02", "2026-01-02"].map((date, index) => ({
          ...f, name: "same.txt", id: "test-file-00000" + index, created_at: date + "T12:00:00Z",
        }));
        await route.fulfill({ response, json: [...files, ...duplicates] });
      }, { times: 1 });
      await pc.getByText("选择附件",{exact:true}).click();
      const same = pc.locator("label.up-check").filter({ hasText: "same.txt" });
      await same.last().waitFor();
      assert.equal(await same.count(), 3);
      assert.ok((await same.first().locator("small").innerText()).trim().length > 0);
      assert.doesNotMatch(await same.first().innerText(), /000000/);
      assert.match(await same.nth(1).innerText(), /000001/);
      assert.match(await same.last().innerText(), /000002/);
      const invoice = pc.locator("label.up-check").filter({ hasText: "invoice.txt" });
      assert.equal(await invoice.locator("small").count(), 0);
      await invoice.getByRole("checkbox").check();
      await button(pc, "保存草稿").click();
      await button(pc, "确认写入文档").waitFor();
      await capture(ctx, pc, "ux11-preview");
      assert.equal(writes, 0);
      const d = (await reports()).drafts[0];
      assert.equal(d.files[0].id, f.id);
      await button(pc, "确认写入文档").click();
      await pc.getByRole("link", { name: "打开已核对的文档" }).waitFor();
      const saved = (await reports()).drafts[0];
      assert.equal(saved.state, "sent");
      const final = join(folder, "open-flow-bot-" + d.id + "-v1.zip");
      assert.equal(execFileSync("unzip", ["-p", final], { encoding: "utf8" }), "准备交付的合同摘要Same bytes in the ZIP");
      assert.equal(writes, 1);
      await capture(ctx, pc, "ux11-sent");
      await pc.getByRole("link", { name: "全部文档投递" }).click();
      await pc.getByRole("heading", { name: "文档投递" }).waitFor();
      const caps = (await request("/me")).capabilities;
      assert.ok(caps.includes("document_history") && !caps.includes("report_history"));
      await pc.getByRole("link", { name: "文件", exact: true }).last().click();
      await pc.getByRole("link", { name: "文档投递", exact: true }).click();
      await pc.getByRole("link", { name: /准备交付的合同摘要/ }).click();
      await pc.getByRole("link", { name: /原对话/ }).click();
      await pc
        .getByLabel("对话消息")
        .getByText(/完成 请准备一个摘要/)
        .first()
        .waitFor();
      await pc.close();
      console.log(
        "PASS UX11.2 no PUT before confirmation, confirmed version → Apache-backed ZIP → independently verified text and attachments"
      );
      const submit = (d, action, extra = {}, status) =>
        request("/reports/drafts/" + d.id, { action, target: d.target, revision: d.revision, ...extra }, { status });
      const make = (body, destination = dest) =>
        request("/documents/drafts", {
          turn: d.chat.turn,
          body,
          target: destination.id,
          target_revision: destination.revision,
        });
      const a = await make("第二份文档");
      const approved = await submit(a, "confirm");
      const decision = async (id) => (await request("/executions/decisions")).items.find((v) => v.id === id);
      assert.equal((await decision(approved.id)).kind, "document_send");
      const revision = await submit(approved, "edit", { body: "更改后文档", files: [] });
      assert.equal(await decision(approved.id), undefined);
      await submit(approved, "send", {}, 409);
      const accepted = await submit(revision, "confirm");
      await submit(accepted, "send", { files: [f.id] }, 409);
      uncertain = true;
      const held = await submit(accepted, "send");
      assert.equal(held.state, "uncertain");
      assert.equal((await decision(held.id)).kind, "document_receipt");
      const inbox = await page("/files/deliveries?draft=" + held.id, false, false, alice, {width:1366,height:768});
      await button(inbox, "核对回执").waitFor();
      assert.equal(new URL(inbox.url()).pathname, "/files/deliveries");
      await inbox.close();
      assert.equal(writes, 2);
      await submit(held, "send", {}, 409);
      assert.equal((await submit(held, "reconcile")).state, "uncertain");
      uncertain = false;
      const refreshed = (await reports()).drafts.find((v) => v.id === held.id);
      assert.equal((await submit(refreshed, "reconcile")).state, "sent");
      assert.equal(writes, 2);
      assert.equal(await readFile(join(folder, "open-flow-bot-" + a.id + "-v" + revision.revision + ".md"), "utf8"), "更改后文档");
      uncertain = true;
      const legacy = await submit(await submit(await make("旧版文档"), "confirm"), "send");
      assert.equal(legacy.state, "uncertain");
      const suffix = `${legacy.id}-v${legacy.approved_version}.md`;
      await rename(join(folder, "open-flow-bot-" + suffix), join(folder, "Wency-" + suffix));
      uncertain = false;
      const recovered = await submit(legacy, "reconcile");
      assert.equal(recovered.state, "sent");
      assert.equal(recovered.receipt, root + "desk/Wency-" + suffix);
      assert.equal(writes, 3);
      console.log(
        "PASS UX11.3 editing invalidates consent, new attachment rejected, uncertain receipt → read-back only, exact remote content"
      );
      const blocked = await submit(await make("重试正文"), "confirm");
      refuse = true;
      const failed = await submit(blocked, "send");
      assert.equal(failed.state, "failed");
      refuse = false;
      const mobile = await page("/jobs/reports?draft=" + blocked.id, false, false, alice, { width: 1366, height: 768 });
      await button(mobile, "确认写入文档").waitFor();
      await mobile.getByRole("link", { name: "文档投递", exact: true }).waitFor();
      assert.equal(new URL(mobile.url()).pathname, "/files/deliveries");
      await mobile.getByRole("heading", {
        level: 1, name: `${failed.repo} · 第 ${failed.approved_version ?? failed.revision} 版`, exact: true,
      }).waitFor();
      assert.equal(await mobile.locator("h1").count(), 1);
      await capture(ctx, mobile, "ux11-retry", ".ws-delivery-summary");
      await button(mobile, "确认写入文档").click();
      await mobile.getByRole("link", { name: "打开已核对的文档" }).waitFor();
      await mobile.close();
      const pending = await submit(await make("留作草稿"), "confirm");
      const off = await request(path, { action: "disconnect", id: dest.id, revision: dest.revision });
      await submit(pending, "send", {}, 409);
      await request("/documents/read", read, { status: 403 });
      await request(path, { ...link, id: dest.id, revision: off.revision, account: "Other" }, { status: 400 });
      const again = await request(path, { ...link, id: dest.id, revision: off.revision });
      const old = (await reports()).drafts.find((v) => v.id === pending.id);
      const fresh = await submit(old, "edit", { body: pending.body });
      assert.equal(fresh.target_revision, again.revision);
      assert.equal(fresh.state, "draft");
      assert.equal((await readdir(folder)).filter((n) => n.startsWith("open-flow-bot-")).length, 3);
      console.log("PASS UX11.4 definite failure → 1366px retry, revoke, renew and fresh version-bound consent");
      await ctx.restart(true, { features: ["webdav_documents"] });
      const before = writes;
      const restricted = await page(await conversation("先整理文字"), false, true, alice, { width: 1366, height: 768 });
      assert.ok(!(await request("/me")).capabilities.includes("report_delivery"));
      await field(restricted, "消息内容").fill("请给我一段摘要");
      await button(restricted, "发送").click();
      await button(restricted, "复制回复").last().waitFor();
      const actions = button(restricted, "更多成果操作").last();
      if (await actions.count()) await actions.click();
      assert.equal(await button(restricted, "发送文档").count(), 0);
      assert.equal(await button(restricted, "整理文档草稿").count(), 0);
      assert.equal(await button(restricted, "确认写入文档").count(), 0);
      await request("/documents/drafts", {
        turn: d.chat.turn, body: "没有投递权限", target: dest.id, target_revision: again.revision,
      }, { status: 403 });
      await submit(fresh, "edit", { body: "禁止修改" }, 403);
      await submit(fresh, "confirm", {}, 403);
      assert.equal(await decision(fresh.id), undefined);
      assert.equal(writes, before);
      const alert = async () => (await request("/notifications")).entries.find(n => n.type === "alert.connection" && n.data.target === dest.id);
      expired = true;
      await request(path, { action: "test", id: dest.id, revision: again.revision }, { status: 403 });
      assert.equal((await alert()).data.active, true);
      expired = false;
      const stale = (await reports()).links.find(l => l.id === dest.id);
      await request(path, { ...link, id: dest.id, revision: stale.revision });
      assert.equal(await alert(), undefined);
      console.log("PASS connection alert resolved after WebDAV authorization recovered");
      console.log("PASS UX11.5 import-only account, new drafts and edits blocked, no send button, approval or remote write");
    },
    true,
    engine
  );
} finally {
  proxy.close();
  proxy.closeAllConnections();
  if (server && server.exitCode === null && server.signalCode === null) {
    const exit = once(server, "exit");
    server.kill("SIGTERM");
    await exit;
  }
  await rm(home, { recursive: true, force: true });
}
