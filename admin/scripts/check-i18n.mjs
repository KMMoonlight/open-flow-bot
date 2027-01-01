import assert from "node:assert/strict";
import { join } from "node:path";
import { fixture, until } from "./queue-fixture.mjs";

const viewport = { width: 1366, height: 768 };

async function checkLayout(page) {
  const overflow = await page.evaluate(() => [...document.querySelectorAll("html,main,.ws-page-content,.ws-settings-panel")]
    .filter(el => el.scrollWidth > el.clientWidth + 1).map(el => [el.className, el.scrollWidth, el.clientWidth]));
  assert.deepEqual(overflow, []);
}

async function inspect(page, ctx, name) {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.allSettled(document.getAnimations().filter(a => a.effect?.getComputedTiming().endTime < 1000).map(a => a.finished));
  });
  await checkLayout(page);
  await page.screenshot({ path: join(ctx.output, "i18n-" + name + ".png"), animations: "disabled" });
  const issues = await page.evaluate(() => Array.from(document.querySelectorAll("button, nav a, th, td, label, .ws-section-label, .ws-settings-panel > *"))
    .filter(el => el.clientWidth && el.scrollWidth > el.clientWidth + 2)
    .map(el => [el.tagName, el.textContent.slice(0, 55), el.scrollWidth - el.clientWidth]));
  assert.deepEqual(issues, [], name + " control overflow");
  const residual = (await page.locator("body").innerText()).split("\n").filter(line =>
    /\p{Script=Han}/u.test(line) && !["简体中文", "开发", "审查", "设置", "完成 设置", "未发送 汉字"].includes(line.trim()));
  assert.deepEqual(residual, [], name + " untranslated interface");
  console.log("PASS", name);
}

await fixture(async ctx => {
  const page = await ctx.page("/login", false, false, {}, viewport);
  const language = page.getByRole("combobox", { name: /界面语言|Language/ });
  const button = name => page.getByRole("button", { name, exact: true });
  const username = page.locator('input[autocomplete="username"]');
  await page.evaluate(() => localStorage.setItem("wency.locale", "unknown"));
  await page.reload();
  assert.equal(await language.inputValue(), "zh-CN");
  await username.fill("设置");
  await language.selectOption("en-US");
  await page.getByRole("heading", { name: "Sign in to your workspace" }).waitFor();
  assert.equal(await username.inputValue(), "设置");
  await inspect(page, ctx, "login");
  const password = page.getByLabel("Password", { exact: true });
  assert.equal(await password.getAttribute("placeholder"), null);
  await password.fill("wrong password");
  await button("Sign in").click();
  await page.getByText("Incorrect username or password").waitFor();
  await language.selectOption("zh-CN");
  await page.getByText("用户名或密码错误").waitFor();
  await language.selectOption("en-US");
  await page.reload();
  await page.getByLabel("Username").waitFor();
  assert.equal(await page.locator("html").getAttribute("lang"), "en-US");
  await language.selectOption("zh-CN");
  await ctx.loginThroughForm(page, "Alpha");
  await page.getByRole("link", { name: "设置", exact: true }).click();
  const draft = page.getByRole("textbox", { name: /^(系统提示词|System prompt)$/ });
  assert.equal(await draft.getAttribute("placeholder"), null);
  await draft.fill("设置 {0} $&");
  assert.equal(await draft.inputValue(), "设置 {0} $&");
  assert.ok(await button("保存偏好").isEnabled());
  const writes = [];
  page.on("request", request => {
    if (request.url().endsWith("/v1/settings") && request.method() === "PUT") writes.push(request.url());
  });
  await button("English").click();
  await page.getByRole("heading", { name: "Preferences", exact: true }).waitFor();
  assert.equal(await draft.inputValue(), "设置 {0} $&");
  assert.deepEqual(writes, []);
  await checkLayout(page);
  await button("English").press("ArrowLeft");
  await until(() => button("简体中文").evaluate(el => el === document.activeElement && el.ariaPressed === "true"), "language focus");
  assert.equal(await draft.inputValue(), "设置 {0} $&");
  await button("English").click();
  await page.reload();
  await button("Save preferences").waitFor();
  assert.ok(await button("Save preferences").isDisabled());
  assert.deepEqual(writes, []);
  await page.getByRole("textbox", { name: "System prompt" }).waitFor();
  await inspect(page, ctx, "preferences");
  if (process.env.WEB_TEST_PREVIEW) {
    await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
    const worker = page.context().serviceWorkers()[0];
    const notification = await worker.evaluate(async () => {
      const previous = self.registration.showNotification;
      const shown = Promise.withResolvers();
      try {
        self.registration.showNotification = async (_, options) => shown.resolve(options.body);
        self.dispatchEvent(new self.PushEvent("push", { data: "private" }));
        return await shown.promise;
      } finally {
        self.registration.showNotification = previous;
      }
    });
    assert.equal(notification, "New task activity");
  }
  await page.getByRole("link", { name: "Account & security" }).click();
  await page.getByRole("heading", { name: "Account & security" }).waitFor();
  await inspect(page, ctx, "account");
  await page.getByRole("link", { name: "Scheduled tasks" }).click();
  await button("New task").first().waitFor();
  await inspect(page, ctx, "jobs");
  await button("New task").first().click();
  await page.getByRole("dialog").waitFor();
  await inspect(page, ctx, "job-form");
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({ state: "hidden" });
  const conversation = await ctx.conversation("文件");
  await page.goto(new URL(conversation, page.url()).href);
  const composer = page.getByRole("textbox", { name: "Message", exact: true });
  await composer.fill("设置");
  await composer.dispatchEvent("keydown", { key: "Enter", isComposing: true });
  assert.equal(await composer.inputValue(), "设置");
  await button("Send").click();
  await page.getByText("完成 设置", { exact: true }).waitFor();
  await composer.fill("未发送 汉字");
  await inspect(page, ctx, "chat");
  const popup = page.waitForEvent("popup");
  await page.evaluate(() => { window.open("/settings", "_blank"); });
  const settings = await popup;
  await settings.getByRole("button", { name: "简体中文" }).click();
  await page.getByRole("textbox", { name: "消息内容" }).waitFor();
  assert.equal(await page.getByRole("textbox", { name: "消息内容" }).inputValue(), "未发送 汉字");
  await settings.getByRole("button", { name: "English" }).click();
  await composer.waitFor();
  assert.equal(await composer.inputValue(), "未发送 汉字");
  await page.getByText("完成 设置", { exact: true }).waitFor();
  assert.equal(ctx.calls.filter(t => t === "设置").length, 1);
  await page.goto(new URL("/", page.url()).href);
  await page.getByRole("heading", { name: "Start a task" }).waitFor();
  await page.getByLabel("Upload chat attachments").setInputFiles({
    name: "draft.txt", mimeType: "text/plain", buffer: Buffer.from("草稿"),
  });
  await button("Remove draft.txt").waitFor();
  for (const [lang, title, picker, choice] of [
    ["English", "Start a task", "Choose model", "Default"],
    ["简体中文", "开始一项工作", "选择模型", "默认"],
  ]) {
    await settings.getByRole("button", { name: lang }).click();
    await page.getByRole("heading", { name: title }).waitFor();
    assert.doesNotMatch(await page.locator(".ws-welcome").innerText(), /已选|selected|1 file/i);
    await button(picker).click();
    const menu = page.getByRole("region", { name: picker });
    const option = menu.getByRole("button", { name: choice }).first();
    await option.waitFor();
    assert.equal(await menu.getByText(picker, { exact: true }).count(), 0);
    await option.press("Escape");
    assert.ok(await button(picker).evaluate(el => el === document.activeElement));
    await checkLayout(page);
  }
  await button("移除 draft.txt").click();
  await settings.getByRole("button", { name: "English" }).click();
  await settings.close();
  await page.close();
  await ctx.restart(true, { gateway: true });
  const admin = await ctx.page("/admin/", false, false, ctx.owner, viewport);
  const picker = admin.getByRole("combobox", { name: /界面语言|Language/ });
  await picker.selectOption("en-US");
  await admin.getByRole("heading", { name: "Gateway overview", exact: true }).waitFor();
  await admin.getByRole("group", { name: "Trend metric" }).waitFor();
  await inspect(admin, ctx, "overview");
  await admin.getByRole("link", { name: "Users", exact: true }).click();
  await admin.getByRole("button", { name: "Set quota for Alpha" }).waitFor();
  await inspect(admin, ctx, "users");
  assert.ok(await admin.locator("td:last-child button").evaluateAll(buttons => buttons.length > 0 && buttons.every(button => {
    const cell = button.closest("td").getBoundingClientRect();
    const rect = button.getBoundingClientRect();
    return rect.left >= cell.left && rect.right <= cell.right;
  })));
  await admin.getByRole("button", { name: "Rate limits" }).click();
  await admin.getByRole("switch", { name: "Enable rate limits" }).waitFor();
  await inspect(admin, ctx, "limits");
  await admin.getByRole("link", { name: "Models", exact: true }).click();
  await admin.getByRole("button", { name: "Add provider" }).first().waitFor();
  await admin.getByText("OpenAI compatible", { exact: true }).first().waitFor();
  await inspect(admin, ctx, "models");
  await picker.selectOption("zh-CN");
  await admin.getByRole("link", { name: "总览", exact: true }).waitFor();
  await admin.reload();
  await admin.getByRole("button", { name: "添加供应商" }).first().waitFor();
  console.log("Login, keyboard, drafts, chat, cross-tab sync, admin and layout passed");
});
