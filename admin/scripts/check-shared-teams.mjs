import { chromium } from "playwright";
import { createServer as createViteServer } from "vite";
import { tmpdir } from "node:os";
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { once } from "node:events";
import { resolve } from "node:path";
import { createServer } from "node:net";
import assert from "node:assert/strict";
const tmp = mkdtempSync(resolve(tmpdir(), "wency-group-ui-"));
const probe = createServer();
probe.listen(0, "127.0.0.1");
await once(probe, "listening");
const addr = "127.0.0.1:" + probe.address().port;
await new Promise((r) => probe.close(r));
const base = "http://" + addr;
const env = {
  PATH: process.env.PATH,
  HOME: process.env.HOME,
  DATA_DIR: tmp,
  ADDR: addr,
  WENCY_SERVER_MODE: "gateway",
  MODEL_PROVIDER: "mock",
  BOT_TEAMS_ENABLED: "1",
};
const bin = resolve(process.env.WENCY_TEST_BIN || "../backend-rs/target/debug") + "/";
const admin = (...args) => execFileSync(bin + "admin", args, { cwd: tmp, env, encoding: "utf8" });
const beta = admin("user", "create", "Beta").trim().split(/\s+/)[0];
const code = (user) => admin("pair", "--user", user).match(/Pairing code: (\S+)/)[1];
const oc = code("default"),
  gc = code(beta);
const child = spawn(bin + "api", [], { env, cwd: tmp, stdio: ["ignore", "pipe", "pipe"] });
const post = async (token, path, body) => {
  const res = await fetch(base + path, {
    method: "POST",
    headers: { "Content-Type": "application/json", Authorization: "Bearer " + token },
    body: JSON.stringify(body),
  });
  if (!res.ok) throw new Error(path + " " + res.status + " " + (await res.text()));
  return res.json();
};
const get = async (token, path) =>
  (await fetch(base + path, { headers: { Authorization: "Bearer " + token } })).json();
let app, browser, owner, guest;
try {
  await Promise.race([
    new Promise((r) =>
      child.stdout.on("data", (d) => {
        if (d.toString().includes("api listening")) r();
      })
    ),
    once(child, "exit").then(() => {
      throw new Error("API quit");
    }),
  ]);
  console.log("api running");
  const pair = async (code) =>
    (await post("", "/v1/pair", { code, device_name: "UI Test", platform: "macos" })).token;
  const o = await pair(oc),
    g = await pair(gc);
  const me = await get(o, "/v1/me");
  assert(me.capabilities.includes("desktop_gateway"));
  process.env.VITE_API_PROXY = base;
  app = await createViteServer({
    server: { port: 0, host: "127.0.0.1", hmr: false },
    cacheDir: tmp + "/vite",
    logLevel: "error",
  });
  await app.listen();
  const web = app.resolvedUrls.local[0].replace(/\/$/, "");
  browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE || undefined,
  });
  const errors = [];
  const privateTeam = {
    id: "local-1",
    name: "项目协作",
    coordinator_id: "private-1",
    revision: 1,
    allow_files: true,
    shared: false,
    my_status: "active",
    my_role: "owner",
    people_count: 1,
    pending_approvals: 0,
    auto_approve_executors: true,
    updated_at: new Date().toISOString(),
  };
  const privatePage = {
    team: privateTeam,
    members: [
      {
        bot_id: "private-1",
        display_name: "校核助手",
        avatar: null,
        role: "核对公开资料",
        enabled: true,
        available: true,
        allow_files: true,
      },
    ],
    people: [{ id: "owner", user_id: "default", status: "active", role: "owner", name: "管理员" }],
    messages: [
      {
        id: "m1",
        seq: 1,
        content: "保密历史",
        files: [],
        mentions: [],
        quotes: [],
        role: "user",
        author_id: "default",
      },
    ],
    assignments: [],
    can_send: true,
    can_manage: true,
    active: false,
    has_more: false,
  };
  async function open(token, local) {
    const p = await browser.newPage({ viewport: { width: 1366, height: 768 }, serviceWorkers: "block" });
    p.setDefaultTimeout(10000);
    p.on("pageerror", (e) => {
      errors.push(e.message);
      console.log("pageerror", e.message);
    });
    p.on("response", (r) => {
      if (r.status() >= 400 && r.url().includes("/v1/")) console.log("api", r.status(), r.url());
    });
    await p.addInitScript((t) => {
      localStorage.setItem("wency.console.token", t);
    }, token);
    if (local) {
      await p.route("**/src/desktop/bridge.ts*", async (route) => {
        const response = await route.fetch();
        const body =
          (await response.text()) +
          "\nsetDesktop({server:location.origin,local:true,token:localStorage.getItem('wency.console.token'),fetch:(...args)=>fetch(...args),listen:()=>()=>{},storeToken:()=>{},changeServer:()=>{},notify:()=>{},enableNotifications:()=>Promise.resolve(true)});\n";
        await route.fulfill({ response, body });
      });
      await p.route("**/v1/**", (route) => {
        const path = new URL(route.request().url()).pathname;
        if (path.startsWith("/v1/shared-teams") || ["/v1/me", "/v1/stream"].includes(path))
          return route.continue();
        const mock = {
          "/v1/teams": [privateTeam],
          "/v1/teams/local-1": privatePage,
          "/v1/bots": [{ id: "private-1", name: "校核助手", avatar: null }],
          "/v1/notifications/activity": { items: [] },
        };
        return route.fulfill({ json: mock[path] ?? [] });
      });
    }
    await p.goto(web + "/teams");
    await p.getByRole("heading", { name: "群聊", exact: true }).waitFor();
    return p;
  }
  const button = (p, name) => p.getByRole("button", { name, exact: true });
  const check = async (p) =>
    assert.equal(
      await p.evaluate(
        () =>
          document.documentElement.scrollWidth > innerWidth ||
          !![...document.querySelectorAll(".ws-send")].some((x) => x.getBoundingClientRect().bottom > innerHeight)
      ),
      false
    );
  owner = await open(o, true);
  await owner.locator(".ws-team-item").filter({ hasText: "项目协作" }).click();
  await owner.getByText("保密历史", { exact: true }).waitFor();
  await button(owner, "群内同事").click();
  await owner.getByText("群文件默认仅成员可读，助手需另行授权。", { exact: false }).waitFor();
  await owner.getByLabel("同事账号名").fill(me.user.name);
  await button(owner, "邀请成员").click();
  await button(owner, "建群并邀请").click();
  await owner.getByText(/该成员已在群内/).waitFor();
  assert(await owner.getByLabel("同事账号名").isEditable());
  assert.equal((await get(o, "/v1/shared-teams")).length, 0);
  await owner.getByLabel("同事账号名").fill("Beta");
  await button(owner, "邀请成员").click();
  const dialog = owner.getByRole("dialog");
  await dialog.waitFor();
  await owner.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  assert(await button(owner, "邀请成员").evaluate((el) => el === document.activeElement));
  await button(owner, "邀请成员").click();
  const publish = owner.waitForRequest((r) => r.url().endsWith("/v1/shared-teams") && r.method() === "POST");
  await button(owner, "建群并邀请").click();
  const publication = JSON.stringify((await publish).postDataJSON());
  assert(!/private-1|保密历史|local-1/.test(publication));
  await owner.waitForURL(/\/teams\/st-/);
  const room = new URL(owner.url()).pathname.split("/").at(-1);
  console.log("published clean", room);
  await check(owner);
  guest = await open(g, false);
  await button(guest, "接受邀请").click();
  const input = guest.getByLabel("群消息", { exact: true });
  await input.waitFor();
  await button(guest, "点名成员").click();
  await guest.locator(".ws-team-picker button").filter({ hasText: "同事" }).click();
  await input.fill("同事消息");
  await input.dispatchEvent("keydown", { key: "Enter", isComposing: true, keyCode: 229 });
  assert.equal(await input.inputValue(), "同事消息");
  await input.press("Shift+Enter");
  await input.pressSequentially("OK");
  await input.press("Enter");
  await guest.locator(".ws-user-text").filter({ hasText: "同事消息" }).waitFor();
  await owner.locator(".ws-user-text").filter({ hasText: "同事消息" }).waitFor();
  await check(guest);
  await check(owner);
  console.log("web and desktop share", guest.viewportSize());
  await guest
    .getByLabel("添加群资料")
    .setInputFiles({ name: "budget.csv", mimeType: "text/csv", buffer: Buffer.from("a,b\n1,2") });
  await guest.getByText("本次文件仅群成员可读。").waitFor();
  await button(guest, "点名成员").click();
  await guest.locator(".ws-team-picker button").filter({ hasText: "校核助手" }).click();
  await guest.getByText("请群主在「群设置」中为该助手开启文件阅读。", { exact: false }).waitFor();
  assert(await button(guest, "发送群消息").isDisabled());
  assert.equal(await guest.getByText("点名的助手可读取所选文件。", { exact: false }).count(), 0);
  await button(guest, "移除点名 校核助手").click();
  await guest.getByText("本次文件仅群成员可读。").waitFor();
  await input.fill("资料内容");
  await button(guest, "发送群消息").click();
  await button(owner, "预览 budget.csv").click();
  await owner.getByText("1,2", { exact: false }).first().waitFor();
  await owner.keyboard.press("Escape");
  const url = "/v1/shared-teams/" + room;
  const original = await get(g, url);
  assert.equal(original.assignments.length, 0);
  assert.deepEqual(original.messages[0].person_mentions, ["default"]);
  assert.equal(original.messages.length, 2);
  await guest.context().setOffline(true);
  await input.fill("离线后补发");
  await input.press("Enter");
  await guest.getByText("待发送 · 1 条").waitFor();
  await guest.context().setOffline(false);
  await guest.locator(".ws-user-text").filter({ hasText: "离线后补发" }).waitFor();
  let lost = false;
  const ids = [];
  await guest.route("**/messages", async (route) => {
    const body = route.request().postDataJSON();
    ids.push(body.client_msg_id);
    if (!lost) {
      lost = true;
      await route.fetch();
      await route.abort("failed");
    } else await route.continue();
  });
  await input.fill("回执丢失重发");
  await input.press("Enter");
  await button(guest, "重试").last().click();
  await guest.getByText("待发送 · 1 条").waitFor({ state: "hidden" });
  assert.equal(ids.length, 2);
  assert.equal(ids[0], ids[1]);
  assert.equal((await get(g, url)).messages.filter((m) => m.content === "回执丢失重发").length, 1);
  await guest.unroute("**/messages");
  await guest.reload();
  await guest.locator(".ws-user-text").filter({ hasText: "离线后补发" }).waitFor();
  assert.equal((await get(g, url)).messages.filter((m) => m.content === "离线后补发").length, 1);
  if (process.env.WENCY_SHARED_SCREENSHOT) await guest.screenshot({ path: process.env.WENCY_SHARED_SCREENSHOT });
  console.log("file, offline, reconnect, refresh ok");
  await button(guest, "点名成员").click();
  await guest.locator(".ws-team-picker button").filter({ hasText: "校核助手" }).click();
  await input.fill("请校核");
  await input.press("Enter");
  await button(owner, "批准执行").click();
  await owner.getByText("等待助手设备上线", { exact: false }).first().waitFor();
  await button(owner, "群设置").click();
  await owner.getByText("已绑定本机", { exact: true }).waitFor();
  await button(owner, "解除绑定").click();
  await owner.getByRole("dialog").getByRole("button", { name: "解除绑定" }).click();
  await owner.getByRole("dialog").waitFor({ state: "hidden" });
  await button(owner, "群设置").click();
  await owner.getByText("等待绑定设备", { exact: true }).waitFor();
  await owner.getByLabel("本机助手 校核助手", { exact: true }).selectOption("private-1");
  await button(owner, "绑定本机").click();
  await owner.getByRole("dialog").getByRole("button", { name: "绑定本机" }).click();
  await owner.getByRole("dialog").waitFor({ state: "hidden" });
  await button(owner, "群内同事").click();
  await button(owner, "设为观察者").click();
  await guest.getByText("观察者 · 只读", { exact: false }).waitFor();
  await button(owner, "移除").click();
  await guest.getByText("群聊访问权限已变更", { exact: false }).waitFor();
  assert.equal(await guest.locator(".ws-user-text").count(), 0);
  assert.deepEqual(errors, []);
  console.log("approval, rebind, revoke ok");
} catch (e) {
  for (const p of [owner, guest].filter(Boolean)) {
    console.log(
      "state",
      await p
        .locator("body")
        .innerText()
        .catch(() => ""),
      p.url()
    );
  }
  throw e;
} finally {
  await browser?.close();
  await app?.close();
  if (child.exitCode === null && child.signalCode === null) {
    const done = once(child, "exit");
    child.kill("SIGTERM");
    await done;
  }
  rmSync(tmp, { recursive: true, force: true });
}
