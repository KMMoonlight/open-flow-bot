import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import { chromium } from "playwright";
import { preview } from "vite";
import { fixture } from "./queue-fixture.mjs";

const outDir = process.env.WENCY_TEST_DESKTOP_DIST || "dist-desktop";
const entries = await readdir(outDir);
assert.deepEqual(entries.sort(), ["assets", "index.html"]);
const { app } = JSON.parse(await readFile("src-tauri/tauri.conf.json", "utf8"));
const main = app.windows.find(window => window.label === "main");
assert.equal(main.title, "OpenFlow");
assert.equal(main.titleBarStyle, "Overlay");
assert.equal(main.hiddenTitle, true);
assert.notEqual(main.decorations, false);
const workspace = app.security.capabilities.find(capability => capability.windows.includes("main"));
assert.ok(workspace.permissions.includes("core:window:allow-start-dragging"));
assert.ok(workspace.permissions.includes("core:window:allow-internal-toggle-maximize"));
const server = await preview({
  mode: "desktop",
  build: { outDir },
  preview: { host: "127.0.0.1", port: 0, open: false },
});
const base = "http://127.0.0.1:" + server.httpServer.address().port;
const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE || undefined });
try {
  await fixture(async ({ api, loginThroughForm, conversation, calls, output }) => {
    const errors = [];
    const requests = [];
    const localPaths = [];
    const tab = await browser.newPage({ viewport: { width: 1366, height: 768 } });
    await tab.emulateMedia({ reducedMotion: "reduce" });
    const checkDragPoint = async (x, y) => {
      assert.ok(await tab.evaluate(([x, y]) => document.elementFromPoint(x, y)?.hasAttribute("data-tauri-drag-region"), [x, y]));
    };
    const checkBrand = async screen => {
      assert.equal(await tab.title(), "OpenFlow");
      await checkDragPoint(400, 28);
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
    await tab.exposeFunction("workspaceRequest", async (token, frame) => {
      localPaths.push(frame.path);
      const headers = { authorization: "Bearer " + token };
      if (frame.contentType) headers["content-type"] = frame.contentType;
      const result = await fetch(api + frame.path, {
        method: frame.method, headers, body: frame.data ? Buffer.from(frame.data, "base64") : undefined,
      });
      return { status: result.status, headers: Object.fromEntries(result.headers), data: Buffer.from(await result.arrayBuffer()).toString("base64") };
    });
    const keychain = new Map();
    await tab.exposeFunction("session", (server, token) => {
      if (token !== undefined) keychain.set(server, token);
      return keychain.get(server) ?? null;
    });
    await tab.exposeFunction("transport", async ({ url, method, headers }, bytes) => {
      assert.equal(new URL(url).origin, api);
      requests.push(method + " " + new URL(url).pathname);
      const response = await fetch(url, { method, headers: Object.fromEntries(headers), body: bytes.length ? Buffer.from(bytes) : undefined });
      if (new URL(url).pathname === "/v1/me" && response.ok) {
        const profile = await response.json();
        profile.capabilities = ["desktop_gateway", "gateway_only"];
        return { status: 200, url, headers: [...response.headers], bytes: [...Buffer.from(JSON.stringify(profile))] };
      }
      return { status: response.status, url, headers: [...response.headers], bytes: [...new Uint8Array(await response.arrayBuffer())] };
    });
    await tab.addInitScript(api => {
      const pending = new Map();
      const update = window.updateFixture = { checks: 0, downloads: 0, installs: 0, version: "0.2.0", mode: "choose" };
      let id = 0;
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
      window.__TAURI_INTERNALS__ = {
        transformCallback: () => ++id,
        unregisterCallback: () => {},
        async invoke(cmd, args, options) {
          if (cmd.startsWith("plugin:event|")) return ++id;
          if (cmd === "workspace_open") return args.token;
          if (cmd === "workspace_close") return;
          if (cmd === "workspace_request") return window.workspaceRequest(args.session, args.frame);
          if (cmd === "set_tray_locale") {
            window.trayLocale = args.locale;
            return;
          }
          if (cmd === "check_update") {
            update.checks++;
            const version = update.version;
            const current = "0.1.0";
            if (update.issue || !version) return { current, issue: update.issue };
            return { current, release: { version, name: "OpenFlow_" + version + "_aarch64.dmg",
              url: "https://github.com/KMMoonlight/open-flow-bot/releases/tag/v" + version, size: 31457280 } };
          }
          if (cmd === "plugin:dialog|save") {
            update.name = args.options.defaultPath;
            return update.mode === "choose" ? null : "/tmp/" + update.name;
          }
          if (cmd === "download_update") {
            update.downloads++;
            if (args.name !== update.name || args.path !== "/tmp/" + update.name) throw "save";
            args.progress.onmessage(42);
            if (update.mode === "hold") return new Promise((resolve, reject) => {
              update.cancel = () => reject("cancelled");
            });
            if (update.mode === "corrupt") throw "integrity";
            args.progress.onmessage(100);
            return;
          }
          if (cmd === "cancel_update_download") return update.cancel();
          if (cmd === "install_update") {
            update.installs++;
            update.installArgs = args;
            if (update.installs === 1) throw "restart";
            return;
          }
          if (cmd === "open_saved_file") {
            update.revealed = args;
            return;
          }
          if (cmd === "plugin:opener|open_url") {
            update.opened = args.url;
            return;
          }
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
    const language = tab.getByRole("combobox", { name: /界面语言|Language/ });
    await tab.waitForFunction(() => window.trayLocale === "zh-CN");
    await address.fill("http://example.org");
    await address.press("Enter");
    await tab.getByRole("alert").filter({ hasText: "远程服务器请使用 HTTPS 地址" }).waitFor();
    await language.selectOption("en-US");
    await tab.waitForFunction(() => window.trayLocale === "en-US");
    const englishAddress = tab.getByLabel("Server address");
    assert.equal(await englishAddress.inputValue(), "http://example.org");
    assert.equal(await tab.getByRole("alert").innerText(), "Use HTTPS for remote servers");
    await englishAddress.fill("https://example.org/path");
    await englishAddress.press("Enter");
    await tab.getByRole("alert").filter({ hasText: "Enter the server domain and port only." }).waitFor();
    await language.selectOption("zh-CN");
    assert.equal(await tab.getByRole("alert").innerText(), "请填写服务器域名和端口，省略页面路径和参数");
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
    await tab.getByLabel("任务内容", { exact: true }).waitFor().catch(async error => {
      console.error({ errors, requests, screen: await tab.locator("body").innerText() });
      throw error;
    });
    const brand = tab.getByRole("link", { name: "OpenFlow", exact: true });
    await brand.waitFor();
    await checkBrand("workspace");
    const search = tab.getByRole("button", { name: "搜索工作空间" });
    const logoBox = await brand.boundingBox();
    const searchBox = await search.boundingBox();
    assert.ok(logoBox.x >= main.trafficLightPosition.x + 72);
    assert.ok(logoBox.x + logoBox.width + 8 <= searchBox.x);
    await checkDragPoint(120, 8);
    await search.click();
    await tab.getByRole("textbox", { name: "搜索工作空间" }).and(tab.locator(":focus")).waitFor();
    await tab.keyboard.press("Escape");
    await search.and(tab.locator(":focus")).waitFor();
    await tab.getByRole("button", { name: "查看助手详情" }).click();
    await tab.getByRole("button", { name: "关闭详情" }).click();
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
    assert.ok(localPaths.some(path => path.startsWith("/v1/conversations")));
    assert.ok(!requests.some(path => path.includes("/v1/conversations")));
    assert.deepEqual(calls, ["桌面重连"]);
    await input.fill("未发送草稿");
    await tab.reload();
    await tab.waitForFunction(() => document.querySelector('textarea[aria-label="消息内容"]')?.value === "未发送草稿");
    assert.equal(await tab.title(), "OpenFlow");
    const updateLink = tab.getByRole("link", { name: "有新版本 v0.2.0" });
    const panel = tab.getByRole("region", { name: "桌面版更新" });
    const check = panel.getByRole("button", { name: "检查更新" });
    const download = panel.getByRole("button", { name: "下载更新" });
    const install = panel.getByRole("button", { name: "安装并重启" });
    const updateState = patch => tab.evaluate(patch => { Object.assign(window.updateFixture, patch); }, patch);
    await updateLink.click();
    await panel.and(tab.locator(":focus")).waitFor();
    await panel.getByText("当前版本 v0.1.0").waitFor();
    assert.equal(await tab.evaluate(() => window.updateFixture.checks), 1);
    assert.ok(await download.evaluate(el => {
      const rect = el.getBoundingClientRect();
      return rect.bottom < innerHeight && el.contains(document.elementFromPoint(rect.x + 8, rect.y + 8))
        && document.documentElement.scrollWidth <= innerWidth;
    }));
    await tab.screenshot({ path: join(output, "openflow-update.png"), animations: "disabled" });
    await tab.getByRole("button", { name: "深色", exact: true }).click();
    await tab.getByRole("button", { name: "English", exact: true }).click();
    await tab.waitForFunction(() => window.trayLocale === "en-US");
    const englishPanel = tab.getByRole("region", { name: "Desktop updates" });
    await englishPanel.getByRole("button", { name: "Download update" }).waitFor();
    await tab.getByRole("link", { name: "Update available · v0.2.0" }).waitFor();
    assert.ok(await englishPanel.evaluate(el => el.scrollWidth <= el.clientWidth && document.documentElement.scrollWidth <= innerWidth));
    await tab.screenshot({ path: join(output, "openflow-update-dark.png"), animations: "disabled" });
    await tab.getByRole("button", { name: "简体中文", exact: true }).click();
    await tab.waitForFunction(() => window.trayLocale === "zh-CN");
    await tab.getByRole("button", { name: "跟随系统", exact: true }).click();
    await panel.getByRole("link", { name: "更新说明" }).click();
    await tab.waitForFunction(() => window.updateFixture.opened === "https://github.com/KMMoonlight/open-flow-bot/releases/tag/v0.2.0");
    await download.click();
    assert.equal(await tab.evaluate(() => window.updateFixture.downloads), 0);
    await updateState({ mode: "hold" });
    await download.press("Enter");
    await panel.getByRole("progressbar", { name: "下载进度" }).waitFor();
    await brand.click();
    await tab.getByRole("link", { name: "正在下载更新 · 42%" }).click();
    await panel.getByRole("button", { name: "取消下载" }).click();
    await download.waitFor();
    assert.equal(await tab.evaluate(() => window.updateFixture.downloads), 1);
    await updateState({ mode: "corrupt" });
    await download.click();
    await panel.getByText("安装包校验失败，请重新下载").waitFor();
    assert.equal(await install.count(), 0);
    await updateState({ mode: "ok" });
    await download.click();
    await panel.getByText("安装包已下载并通过校验").waitFor();
    await panel.getByText("将安装 v0.2.0 并重启 OpenFlow，正在运行的本机任务会中断。").waitFor();
    assert.equal(await tab.evaluate(() => window.updateFixture.installs), 0);
    assert.ok(await install.evaluate(el => {
      const rect = el.getBoundingClientRect();
      return rect.bottom < innerHeight && el.contains(document.elementFromPoint(rect.x + 8, rect.y + 8));
    }));
    await tab.screenshot({ path: join(output, "openflow-install.png"), animations: "disabled" });
    await tab.getByRole("button", { name: "深色", exact: true }).click();
    await tab.getByRole("button", { name: "English", exact: true }).click();
    await englishPanel.getByRole("button", { name: "Install and restart" }).waitFor();
    assert.ok(await englishPanel.evaluate(el => el.scrollWidth <= el.clientWidth && document.documentElement.scrollWidth <= innerWidth));
    await tab.screenshot({ path: join(output, "openflow-install-dark.png"), animations: "disabled" });
    await tab.getByRole("button", { name: "简体中文", exact: true }).click();
    await tab.getByRole("button", { name: "跟随系统", exact: true }).click();
    await install.click();
    await panel.getByText("新版启动失败，已恢复旧版。请重试或在访达中打开 DMG 手动安装。").waitFor();
    assert.deepEqual(await tab.evaluate(() => window.updateFixture.installArgs), { name: "OpenFlow_0.2.0_aarch64.dmg" });
    await panel.getByRole("button", { name: "在访达中显示" }).click();
    assert.deepEqual(await tab.evaluate(() => window.updateFixture.revealed),
      { path: "/tmp/OpenFlow_0.2.0_aarch64.dmg", mode: "reveal" });
    assert.equal(await tab.evaluate(() => window.updateFixture.downloads), 3);
    await tab.getByRole("button", { name: "隐藏此版本的更新提示" }).click();
    await install.press("Enter");
    await panel.getByText("正在安装 v0.2.0…").waitFor();
    assert.equal(await install.isDisabled(), true);
    assert.equal(await check.isDisabled(), true);
    assert.equal(await panel.getByRole("button", { name: "重新下载" }).isDisabled(), true);
    assert.equal(await tab.evaluate(() => window.updateFixture.installs), 2);
    await tab.reload();
    await download.waitFor();
    assert.equal(await updateLink.count(), 0);
    await updateState({ version: "0.3.0" });
    await check.click();
    await tab.getByRole("link", { name: "有新版本 v0.3.0" }).waitFor();
    await updateState({ issue: "network" });
    await check.click();
    await panel.getByText("连接 GitHub 失败，请检查网络后重试").waitFor();
    await download.waitFor();
    await updateState({ issue: "unpublished" });
    await check.click();
    await panel.getByText("GitHub 暂无可访问的公开正式版").waitFor();
    assert.equal(await panel.getByText("连接 GitHub 失败，请检查网络后重试").count(), 0);
    assert.equal(await download.count(), 0);
    await tab.getByRole("button", { name: "English", exact: true }).click();
    await englishPanel.getByText("No public release is available on GitHub yet.").waitFor();
    assert.ok(await englishPanel.evaluate(el => el.scrollWidth <= el.clientWidth && document.documentElement.scrollWidth <= innerWidth));
    await tab.getByRole("button", { name: "简体中文", exact: true }).click();
    await updateState({ issue: null, version: null });
    await check.press("Enter");
    await panel.getByText("已是最新版本").waitFor();
    assert.equal(await panel.getByText("GitHub 暂无可访问的公开正式版").count(), 0);
    assert.equal(await tab.evaluate(() => window.updateFixture.checks), 5);
    assert.equal(requests.filter(r => r.startsWith("PUT /v1/settings")).length, 0);
    console.log("PASS desktop updates at 1366x768, manual and automatic checks, dismissal, download, cancellation, integrity failure, Finder, install, rollback and restart retry");
    await tab.getByRole("link", { name: "设置", exact: true }).click();
    await checkDragPoint(400, 12);
    const enable = tab.getByRole("button", { name: "开启桌面通知" });
    const disable = tab.getByRole("button", { name: "关闭桌面通知" });
    const popups = tab.getByRole("switch", { name: "任务通知" });
    await tab.evaluate(() => { window.Notification.requestPermission = async () => "denied"; });
    await enable.click();
    const permission = tab.getByText("可在 macOS 系统设置中允许 OpenFlow 发送通知");
    await permission.waitFor();
    await tab.evaluate(() => { window.Notification.requestPermission = async () => "granted"; });
    await enable.click();
    await disable.waitFor();
    await permission.waitFor({ state: "hidden" });
    await tab.reload();
    await disable.waitFor();
    assert.equal(await popups.getAttribute("aria-checked"), "true");
    await disable.click();
    await enable.waitFor();
    assert.equal(await popups.getAttribute("aria-checked"), "true");
    assert.ok(!localPaths.some(path => path.startsWith("/v1/web-push")));
    console.log("PASS desktop notification denial, retry, reload and disable with independent task popups");
    await tab.getByRole("button", { name: "退出登录", exact: true }).click();
    const logout = tab.getByRole("dialog", { name: "退出登录？" });
    await logout.getByRole("button", { name: "取消" }).and(tab.locator(":focus")).waitFor();
    assert.ok(keychain.get(api));
    await logout.getByRole("button", { name: "退出登录", exact: true }).click();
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
    console.log("PASS desktop connection, recovery, 1366x768 and 1440x1000, logout, gateway switch, login, local requests, draft and single send");
  });
} finally {
  await browser.close();
  await server.close();
}
