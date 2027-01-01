import assert from "node:assert/strict";
import { readdir } from "node:fs/promises";
import { join } from "node:path";
import { chromium } from "playwright";
import { preview } from "vite";
import { fixture } from "./queue-fixture.mjs";

const entries = await readdir("dist-desktop");
assert.deepEqual(entries.sort(), ["assets", "index.html"]);
const server = await preview({
  mode: "desktop",
  preview: { host: "127.0.0.1", port: 0, open: false },
});
const base = "http://127.0.0.1:" + server.httpServer.address().port;
const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE || undefined });
try {
  await fixture(async ({ api, loginThroughForm, conversation, calls, output }) => {
    const errors = [];
    const requests = [];
    const sockets = [];
    const tab = await browser.newPage({ viewport: { width: 1366, height: 768 } });
    await tab.emulateMedia({ reducedMotion: "reduce" });
    const checkBrand = async screen => {
      assert.equal(await tab.title(), "OpenFlow");
      const logo = tab.getByText("OpenFlow", { exact: true }).filter({ visible: true });
      await logo.waitFor();
      const icon = logo.locator("img");
      await icon.evaluate(img => img.decode());
      assert.match(await icon.getAttribute("src"), /openflow-.*\.svg$/);
      assert.ok(await logo.evaluate(el => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().height <= 32));
      await tab.evaluate(() => document.fonts.ready);
      await tab.screenshot({ path: join(output, "openflow-" + screen + ".png"), fullPage: true, animations: "disabled" });
    };
    tab.setDefaultTimeout(8000);
    tab.on("pageerror", e => errors.push(e.message));
    tab.on("websocket", socket => socket.on("framereceived", ({ payload }) => {
      if (JSON.parse(payload).type === "hello") sockets.push(socket.url());
    }));
    const keychain = new Map();
    await tab.exposeFunction("session", (server, token) => {
      if (token !== undefined) keychain.set(server, token);
      return keychain.get(server) ?? null;
    });
    await tab.exposeFunction("transport", async ({ url, method, headers }, bytes) => {
      assert.equal(new URL(url).origin, api);
      requests.push(method + " " + new URL(url).pathname);
      const response = await fetch(url, { method, headers: Object.fromEntries(headers), body: bytes.length ? Buffer.from(bytes) : undefined });
      return { status: response.status, url, headers: [...response.headers], bytes: [...new Uint8Array(await response.arrayBuffer())] };
    });
    await tab.addInitScript(api => {
      const pending = new Map();
      let id = 0;
      window.__TAURI_INTERNALS__ = {
        transformCallback: () => ++id,
        unregisterCallback: () => {},
        async invoke(cmd, args, options) {
          if (cmd === "prepare_server") {
            if (args.server !== api && args.server !== "https://other.example") throw "服务器连接失败，请重试";
            return;
          }
          if (cmd === "read_session" || cmd === "write_session") return window.session(args.server, args.token);
          if (cmd.startsWith("plugin:notification|")) return;
          if (cmd === "plugin:http|fetch") {
            const config = JSON.parse(decodeURIComponent(options.headers["client-config"]));
            pending.set(++id, { config, bytes: Array.from(args) });
            return id;
          }
          if (cmd === "plugin:http|fetch_send") {
            const { config, bytes } = pending.get(args.rid);
            pending.delete(args.rid);
            if (new URL(config.url).origin !== api) {
              if (config.headers.some(([key]) => key === "authorization")) throw new Error("unexpected credentials");
              throw new Error("offline");
            }
            const { bytes: body, ...result } = await window.transport(config, bytes);
            pending.set(++id, body);
            return { ...result, rid: id };
          }
          if (cmd === "plugin:http|fetch_read_body") {
            const data = pending.get(args.rid);
            pending.delete(args.rid);
            return data ? [...data, 0] : [1];
          }
          if (cmd.includes("cancel")) return;
          throw new Error(cmd);
        },
      };
    }, api);
    const address = tab.getByRole("textbox", { name: "服务器地址" });
    const connect = tab.getByRole("button", { name: "连接", exact: true });
    const change = tab.getByRole("button", { name: "更换服务器" });
    const username = tab.getByLabel("用户名", { exact: true });
    await tab.goto(base);
    await address.waitFor();
    await checkBrand("connect");
    assert.equal(requests.length, 0);
    for (const [width, height] of [[1440, 1000], [1366, 768]]) {
      await tab.setViewportSize({ width, height });
      await address.fill("http://example.org");
      await address.press("Enter");
      await tab.getByRole("alert").filter({ hasText: "HTTPS" }).waitFor();
      assert.equal(await address.evaluate(node => document.activeElement === node), true);
      assert.equal(await tab.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
      const box = await connect.boundingBox();
      assert.ok(box.y + box.height <= height);
      await address.fill("wrong.example");
      await connect.click();
      await tab.getByRole("alert").filter({ hasText: "重试" }).waitFor();
      assert.equal(await address.inputValue(), "wrong.example");
      assert.equal(await tab.evaluate(() => localStorage.getItem("wency.desktop.server")), null);
    }
    await address.fill(api);
    await connect.click();
    await username.waitFor();
    await checkBrand("login");
    assert.equal(await tab.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    await change.click();
    await tab.getByRole("button", { name: "取消" }).click();
    await username.waitFor();
    await tab.reload();
    await username.waitFor();
    assert.equal(await tab.evaluate(() => localStorage.getItem("wency.desktop.server")), api);
    await loginThroughForm(tab);
    await tab.getByLabel("任务内容", { exact: true }).waitFor();
    await tab.getByRole("link", { name: "OpenFlow", exact: true }).waitFor();
    await checkBrand("workspace");
    assert.equal(requests.filter(r => r === "POST /v1/auth/login").length, 1);
    assert.equal(await tab.evaluate(() => localStorage.getItem("wency.console.token")), null);
    const path = await conversation("桌面端验收");
    await tab.goto(base + path);
    const input = tab.getByRole("textbox", { name: "消息内容" });
    await input.fill("桌面重连");
    await input.dispatchEvent("keydown", { key: "Enter", isComposing: true });
    assert.equal(await input.inputValue(), "桌面重连");
    assert.equal(calls.length, 0);
    await input.press("Enter");
    await tab.getByText("完成 桌面重连", { exact: true }).waitFor();
    assert.deepEqual(sockets, [api.replace("http:", "ws:") + "/v1/stream"]);
    assert.deepEqual(calls, ["桌面重连"]);
    await input.fill("未发送草稿");
    await tab.reload();
    await tab.waitForFunction(() => document.querySelector('textarea[aria-label="消息内容"]')?.value === "未发送草稿");
    assert.equal(await tab.title(), "OpenFlow");
    await tab.getByRole("link", { name: "设置", exact: true }).click();
    await tab.getByRole("button", { name: "退出登录", exact: true }).click();
    await change.click();
    await address.fill("other.example");
    await connect.click();
    await tab.getByText("连接服务器失败，请重试或更换服务器").waitFor();
    await change.click();
    await address.fill(api);
    await connect.click();
    await username.waitFor();
    assert.equal(keychain.get(api), null);
    assert.deepEqual(errors, []);
    console.log("PASS desktop connection, recovery, 1366x768 and 1440x1000, logout, server switch, login, WebSocket, draft and single send");
  });
} finally {
  await browser.close();
  await server.close();
}
