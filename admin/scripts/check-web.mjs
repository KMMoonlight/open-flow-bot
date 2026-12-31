import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import net from 'node:net';
import { mkdtemp, mkdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { applyPreviewPolicy, checkChat } from './check-chat.mjs';

const adminDir = fileURLToPath(new URL('..', import.meta.url));
const scratch = await mkdtemp(path.join(tmpdir(), 'wency-web-test-'));
const output = path.join(adminDir, 'test-results');
await mkdir(output, { recursive: true });
const children = [];
let browser;
let mcp;
const errors = [];
const layoutFailures = [];

async function freePort() {
  const server = net.createServer();
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  await new Promise((resolve) => server.close(resolve));
  return port;
}
function start(command, args, options) {
  const process = spawn(command, args, { stdio: 'pipe', ...options });
  let log = '';
  process.stdout.on('data', (chunk) => { log = (log + chunk).slice(-8000); });
  process.stderr.on('data', (chunk) => { log = (log + chunk).slice(-8000); });
  process.on('error', (error) => { log += error.message; });
  children.push(process);
  process.output = () => log;
  return process;
}
async function ready(url, process) {
  for (let attempt = 0; attempt < 200; attempt++) {
    if (process.exitCode !== null) throw new Error(process.output());
    const response = await fetch(url).catch(() => null);
    if (response?.ok) return;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`Service did not start: ${url}\n${process.output()}`);
}
async function noOverflow(page, label) {
  const dimensions = await page.evaluate(() => ({
    viewport: document.documentElement.clientWidth,
    page: document.documentElement.scrollWidth,
  }));
  if (dimensions.page > dimensions.viewport + 1) {
    const overflow = await page.evaluate(() => [...document.querySelectorAll('main *')]
      .filter((element) => element.getBoundingClientRect().right > document.documentElement.clientWidth + 1)
      .slice(0, 5).map((element) => ({ tag: element.tagName, classes: element.className })));
    layoutFailures.push({ label, ...dimensions, overflow });
  }
}
async function api(page, method, url, data) {
  const token = await page.evaluate(() => localStorage.getItem('wency.console.token'));
  const response = await page.request.fetch(url, { method, data, headers: { authorization: `Bearer ${token}` } });
  assert.ok(response.ok(), `${method} ${url}: ${response.status()} ${await response.text()}`);
  return response.status() === 204 ? null : response.json();
}
async function closeDialog(page) {
  await page.getByRole('dialog').waitFor({ state: 'hidden' });
}

try {
  const apiPort = await freePort();
  const webPort = await freePort();
  const base = `http://127.0.0.1:${webPort}`;
  const backend = start(path.resolve(adminDir, '../backend-rs/target/debug/api'), [], {
    cwd: scratch,
    env: { ...process.env, CONVERSATION_QUEUE_ENABLED: '0', ADDR: `127.0.0.1:${apiPort}`, DATA_DIR: path.join(scratch, 'data'),
      MODEL_PROVIDER: 'mock', TURN_INLINE: '1', SCHEDULER_ENABLED: '0', BACKUP_ENABLED: '0',
      RATE_LIMIT_ENABLED: '0', BROWSER_ENABLED: '0', EXECUTOR_URL: 'http://127.0.0.1:9',
      ALLOW_PRIVATE_URLS: '1', RUST_LOG: 'warn', PUBLIC_BASE_URL: base,
    },
  });
  await ready(`http://127.0.0.1:${apiPort}/v1/setup/status`, backend);
  const frontend = start(process.execPath, [path.join(adminDir, 'node_modules/vite/bin/vite.js'), ...(process.env.WEB_TEST_PREVIEW ? ['preview'] : []), '--host', '127.0.0.1', '--port', String(webPort), '--strictPort'], {
    cwd: adminDir, env: { ...process.env, VITE_API_PROXY: `http://127.0.0.1:${apiPort}` },
  });
  await ready(base, frontend);
  browser = await chromium.launch({ headless: true, executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE || undefined });
  const context = await browser.newContext({ viewport: { width: 1440, height: 1000 } });
  await applyPreviewPolicy(context);
  const page = await context.newPage();
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('**/v1/setup/status', route => route.fulfill({ status: 503, json: {} }));
  await page.goto(`${base}/admin/`);
  await page.getByText('重新连接服务以继续初始化。').waitFor();
  await page.unroute('**/v1/setup/status');
  await page.getByRole('button', { name: '重试', exact: true }).click();
  await page.getByLabel('密码', { exact: true }).fill('admin-smoke-password');
  await page.getByLabel('确认密码', { exact: true }).fill('admin-smoke-password');
  await page.getByRole('button', { name: '保存并进入' }).click();
  await page.getByRole('heading', { name: '总览', exact: true }).waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.dataset.app), 'admin');

  await page.getByRole('link', { name: '配置模型服务' }).waitFor();
  console.log('PASS: initial setup recovers from a failed request and links to model configuration');

  await page.goto(`${base}/admin/users`);
  await page.getByRole('button', { name: '新建用户' }).click();
  await page.getByLabel('名称', { exact: true }).fill('Web Member');
  await page.getByLabel('登录密码', { exact: true }).fill('member-smoke-password');
  await page.getByRole('button', { name: '创建', exact: true }).click();
  await closeDialog(page);
  await page.getByText('Web Member', { exact: true }).waitFor();
  console.log('PASS: administrator creates a user with a Web login password');

  await page.goto(`${base}/settings`);
  const prompt = page.getByLabel('系统提示词', { exact: true });
  await prompt.fill('submitted setting');
  const savedSettings = await api(page, 'GET', `${base}/v1/settings`);
  let releaseSave;
  const saveGate = new Promise(resolve => { releaseSave = resolve; });
  await page.route('**/v1/settings', async route => {
    if (route.request().method() !== 'PUT') return route.continue();
    await saveGate;
    await route.fulfill({ json: { ...savedSettings, system_prompt: 'submitted setting' } });
  });
  const saveRequest = page.waitForRequest(req => req.method() === 'PUT' && req.url().endsWith('/v1/settings'));
  await page.getByRole('button', { name: '保存偏好' }).click();
  await saveRequest;
  await prompt.fill('next edit');
  releaseSave();
  await page.getByText('系统提示词已保存', { exact: true }).waitFor();
  assert.equal(await prompt.inputValue(), 'next edit');
  await page.unroute('**/v1/settings');
  console.log('PASS: late settings response preserves the next unsaved edit');

  await api(page, 'POST', `${base}/v1/memories`, { content: 'memory-check before' });
  await page.goto(`${base}/memories`);
  await page.getByText('memory-check before', { exact: true }).waitFor();
  const searchResults = page.waitForResponse(res => res.url().includes('/v1/memories/search?'));
  await page.getByPlaceholder('搜索记忆').fill('memory-check');
  await searchResults;
  await page.getByTitle('编辑', { exact: true }).click();
  const memory = page.getByRole('dialog').getByLabel('内容');
  assert.equal(await memory.inputValue(), 'memory-check before');
  await memory.fill('memory-check after');
  await page.getByRole('dialog').getByRole('button', { name: '保存', exact: true }).click();
  await closeDialog(page);
  await page.getByText('memory-check after', { exact: true }).waitFor();
  await page.getByRole('button', { name: '清除搜索' }).click();
  await page.getByText('语义搜索', { exact: true }).waitFor({ state: 'hidden' });
  await page.getByText('memory-check after', { exact: true }).waitFor();
  assert.equal(await page.getByText('memory-check before', { exact: true }).count(), 0);
  console.log('PASS: editing a memory refreshes both search and the unfiltered list');

  await page.goto(`${base}/bots`);
  for (const name of ['写作 Bot', '资料研究 Bot']) {
    await page.getByRole('button', { name: '新建助手', exact: true }).first().click();
    await page.getByLabel('名称', { exact: true }).fill(name);
    await page.getByRole('button', { name: '创建助手', exact: true }).click();
    await closeDialog(page);
    await page.locator("main").getByText(name, { exact: true }).waitFor();
    await page.getByRole('navigation', { name: '助手列表' }).getByRole('button', { name: new RegExp(name) }).waitFor();
  }
  await page.goto(base);
  await page.getByRole('heading', { name: '开始一项工作' }).waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.dataset.app), 'workspace');
  assert.equal(await page.getByRole('link', { name: '用户', exact: true }).count(), 0);
  const botList = page.getByRole('navigation', { name: '助手列表' });
  await page.getByRole('button', { name: '搜索工作空间', exact: true }).click();
  await page.getByRole('textbox', { name: '搜索工作空间', exact: true }).fill('资料研究');
  const matches = page.locator('.ws-sidebar .ws-lookup-source');
  await matches.filter({ hasText: '资料研究 Bot' }).waitFor();
  assert.equal(await matches.count(), 1);
  assert.equal(await botList.count(), 0);
  await page.getByRole('button', { name: '搜索工作空间', exact: true }).click();
  await botList.getByRole('button', { name: /写作 Bot/ }).click();
  await page.getByRole('button', { name: '查看助手详情', exact: true }).getByText('写作 Bot', { exact: true }).waitFor();
  await page.getByRole('button', { name: '查看助手详情', exact: true }).click();
  await page.getByRole('complementary', { name: '助手详情' }).getByRole('heading', { name: '写作 Bot' }).waitFor();
  await page.getByRole('button', { name: '关闭详情' }).click();
  await page.getByLabel('上传对话附件').setInputFiles({ name: 'web-note.txt', mimeType: 'text/plain', buffer: Buffer.from('A real uploaded attachment') });
  await page.getByRole('button', { name: '移除 web-note.txt' }).waitFor();
  await page.getByRole('textbox', { name: '任务内容' }).fill('/echo home-start-response');
  await page.getByRole('textbox', { name: '任务内容' }).press('Enter');
  await page.getByLabel('对话消息').getByText('home-start-response', { exact: true }).waitFor();
  await page.getByLabel('对话消息').getByRole('button', { name: 'web-note.txt', exact: true }).waitFor();
  const homeConversation = await api(page, 'GET', `${base}/v1${new URL(page.url()).pathname}`);
  const allBots = await api(page, 'GET', `${base}/v1/bots`);
  assert.equal(homeConversation.bot_id, allBots.find((bot) => bot.name === '写作 Bot').id);
  console.log('PASS: Bot search, live Bot list, details and keyboard send with a real attachment');

  await page.goto(`${base}/conversations`);
  await page.getByRole('button', { name: '新建对话', exact: true }).first().click();
  await page.getByLabel('标题', { exact: true }).fill('Web 跨设备会话');
  await page.getByRole('dialog').getByLabel('助手', { exact: true }).selectOption({ label: '写作 Bot' });
  await page.getByRole('button', { name: '创建对话', exact: true }).click();
  await closeDialog(page);
  await page.getByRole('textbox', { name: '消息内容' }).fill('/echo web-smoke-response');
  await page.getByRole('button', { name: '发送', exact: true }).click();
  await page.getByLabel('对话消息').getByText('web-smoke-response', { exact: true }).waitFor();
  await page.reload();
  await page.getByLabel('对话消息').getByText('web-smoke-response', { exact: true }).waitFor();
  const chatUrl = page.url();
  assert.equal(await page.getByRole('heading', { name: 'Web 跨设备会话' }).count(), 1);
  console.log('PASS: multiple Bots and conversation replies');

  await checkChat({ context, base, api, output, errors });

  await page.goto(`${base}/secrets`);
  await page.getByRole('button', { name: '新增密钥', exact: true }).click();
  await page.getByLabel('名称', { exact: true }).fill('external_api_token');
  await page.getByLabel('值', { exact: true }).fill('Bearer smoke-private-token');
  await page.getByRole('button', { name: '保存', exact: true }).click();
  await closeDialog(page);
  await page.getByText('external_api_token', { exact: true }).waitFor();
  assert.equal(await page.getByText('Bearer smoke-private-token', { exact: true }).count(), 0);

  let authenticatedCalls = 0;
  mcp = createServer(async (request, response) => {
    let body = '';
    for await (const chunk of request) body += chunk;
    if (request.headers.authorization !== 'Bearer smoke-private-token') { response.writeHead(401).end(); return; }
    authenticatedCalls++;
    const message = JSON.parse(body || '{}');
    const result = message.method === 'initialize'
      ? { protocolVersion: '2024-11-05', capabilities: { tools: {} }, serverInfo: { name: 'test', version: '1' } }
      : { tools: [{ name: 'ping', description: 'Smoke test tool', inputSchema: { type: 'object', properties: {} } }] };
    response.writeHead(200, { 'content-type': 'application/json' });
    response.end(JSON.stringify({ jsonrpc: '2.0', id: message.id ?? 1, result }));
  });
  await new Promise((resolve) => mcp.listen(0, '127.0.0.1', resolve));
  await page.goto(`${base}/mcp`);
  await page.getByRole('button', { name: '添加服务', exact: true }).first().click();
  await page.getByLabel('名称', { exact: true }).fill('外部服务回归');
  await page.getByLabel('URL', { exact: true }).fill(`http://127.0.0.1:${mcp.address().port}/mcp`);
  await page.getByLabel('已保存的凭证', { exact: true }).selectOption('external_api_token');
  await page.getByRole('button', { name: '添加', exact: true }).click();
  await closeDialog(page);
  await page.getByText('外部服务回归', { exact: true }).first().waitFor();
  assert.ok(authenticatedCalls > 0, 'MCP request must use the saved credential');
  console.log('PASS: encrypted credentials connect to an authenticated MCP service');

  const mobile = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, storageState: await context.storageState() });
  const phone = await mobile.newPage();
  phone.on('pageerror', (error) => errors.push(error.message));
  await phone.goto(`${base}/bots`);
  await phone.locator('main').getByText('写作 Bot', { exact: true }).waitFor();
  await phone.getByRole('button', { name: '打开菜单' }).click();
  await phone.getByRole('dialog', { name: '导航菜单' }).waitFor();
  assert.equal(await phone.evaluate(() => document.body.style.overflow), 'hidden');
  await phone.keyboard.press('Escape');
  await phone.getByRole('dialog').waitFor({ state: 'hidden' });
  assert.ok(await phone.getByRole('button', { name: '打开菜单' }).evaluate((element) => document.activeElement === element), 'Closing navigation must restore focus after its exit');
  await phone.getByRole('button', { name: '新建助手', exact: true }).click();
  const bounds = await phone.getByRole('dialog').boundingBox();
  assert.ok(bounds.x >= 0 && bounds.x + bounds.width <= 390);
  await phone.keyboard.press('Escape');
  await phone.screenshot({ path: path.join(output, 'mobile-bots.png'), fullPage: true, animations: 'disabled' });
  await phone.goto(chatUrl);
  await phone.getByLabel('对话消息').getByText('web-smoke-response', { exact: true }).waitFor();
  const composerBounds = await phone.getByRole('textbox', { name: '消息内容' }).boundingBox();
  assert.ok(composerBounds.y > 0 && composerBounds.y + composerBounds.height < 844, 'Mobile composer must stay in the viewport');
  await phone.getByRole('textbox', { name: '消息内容' }).fill('手机换行');
  await phone.getByRole('textbox', { name: '消息内容' }).press('Enter');
  assert.equal(await phone.getByRole('textbox', { name: '消息内容' }).inputValue(), '手机换行\n');
  await phone.getByRole('button', { name: '查看助手详情', exact: true }).click();
  await phone.getByRole('dialog', { name: '助手详情' }).waitFor();
  assert.equal(await phone.evaluate(() => document.body.style.overflow), 'hidden');
  await phone.keyboard.press('Escape');
  await closeDialog(phone);
  assert.ok(await phone.getByRole('button', { name: '查看助手详情', exact: true }).evaluate((element) => document.activeElement === element), 'Closing details must restore focus after its exit');
  await phone.emulateMedia({ reducedMotion: 'reduce' });
  await phone.goto(base);
  await phone.getByRole('heading', { name: '开始一项工作' }).waitFor();
  assert.equal(await phone.evaluate(() => document.getAnimations().length), 0, 'Reduced motion must disable UI animation, including loading indicators');
  await phone.getByRole('button', { name: '打开菜单' }).click();
  await phone.getByRole('dialog', { name: '导航菜单' }).waitFor();
  await phone.keyboard.press('Escape');
  await closeDialog(phone);
  assert.equal(await phone.evaluate(() => document.body.style.overflow), '');
  await phone.emulateMedia({ reducedMotion: 'no-preference' });
  console.log('PASS: mobile navigation, scroll locking and form dialogs');
  console.log('PASS: animated panels restore focus; reduced motion disables animations and releases scroll lock');

  const workspacePaths = ['/', '/bots', '/conversations', '/connections/credentials', '/connections', '/account', '/settings', '/jobs', '/approvals', '/notifications', '/files', '/memories', '/skills', '/goals', '/subagents', '/snapshots', '/webhooks', '/hooks', '/devices', '/search'];
  const adminPaths = ['/admin/', '/admin/users', '/admin/config', '/admin/models', '/admin/plugins', '/admin/backups', '/admin/audit', '/admin/api-docs', '/admin/account'];
  let totalChecked = 0;
  for (const width of [320, 390, 768, 1440]) {
    await page.setViewportSize({ width, height: 1000 });
    const routes = width >= 1024 ? [...workspacePaths, ...adminPaths] : [...workspacePaths, '/admin/'];
    for (const route of routes) {
      await page.goto(`${base}${route}`);
      await page.locator('main h1').waitFor();
      await page.locator('.skeleton').last().waitFor({ state: 'hidden', timeout: 20000 });
      assert.equal(await page.locator('h1:visible').count(), 1, `${route} at ${width}px needs one visible page title`);
      if (width < 1024 && route === '/admin/') {
        await page.getByRole('heading', { name: '在桌面端打开管理后台' }).waitFor();
        await page.getByRole('link', { name: '打开用户端' }).waitFor();
      }
      await noOverflow(page, `${route} at ${width}px`);
      totalChecked++;
    }
    console.log(`CHECKED: ${routes.length} pages at ${width}px`);
  }
  assert.deepEqual(layoutFailures, [], 'Pages must fit their viewport');
  console.log(`PASS: all ${totalChecked} page/viewport combinations with one visible page title and no horizontal page overflow`);
  await page.goto(`${base}/bots`);
  await page.locator('main').getByText('写作 Bot', { exact: true }).waitFor();
  await page.screenshot({ path: path.join(output, 'desktop-bots.png'), fullPage: true, animations: 'disabled' });
  await page.goto(base);
  await page.getByRole('heading', { name: '开始一项工作' }).waitFor();
  await page.screenshot({ path: path.join(output, 'workspace-desktop.png'), fullPage: true, animations: 'disabled' });
  await phone.goto(base);
  await phone.getByRole('heading', { name: '开始一项工作' }).waitFor();
  await phone.screenshot({ path: path.join(output, 'workspace-mobile.png'), fullPage: true, animations: 'disabled' });
  await page.goto(`${base}/admin/users`);
  await page.getByText('Web Member', { exact: true }).waitFor();
  await page.reload();
  await page.getByText('Web Member', { exact: true }).waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.dataset.app), 'admin');
  await page.screenshot({ path: path.join(output, 'admin-users.png'), fullPage: true, animations: 'disabled' });

  const memberContext = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  const member = await memberContext.newPage();
  member.on('pageerror', (error) => errors.push(error.message));
  await member.goto(`${base}/login`);
  await member.getByLabel('用户名', { exact: true }).fill('Web Member');
  await member.getByLabel('密码', { exact: true }).fill('member-smoke-password');
  await member.getByRole('button', { name: '登录', exact: true }).click();
  await member.getByRole('heading', { name: '开始一项工作', exact: true }).waitFor();
  await member.getByRole('button', { name: '打开菜单' }).click();
  assert.equal(await member.getByRole('dialog').getByRole('link', { name: '用户', exact: true }).count(), 0);
  assert.equal(await member.getByRole('dialog').getByRole('link', { name: '管理后台' }).count(), 0);
  await member.keyboard.press('Escape');
  await member.goto(`${base}/admin/users`);
  await member.getByRole('heading', { name: '使用管理员账号进入管理后台' }).waitFor();
  assert.equal(await member.getByRole('button', { name: '新建用户' }).count(), 0);
  await member.goto(`${base}/secrets`);
  await member.getByText('添加第一个密钥', { exact: true }).waitFor();
  assert.equal(await member.getByText('external_api_token', { exact: true }).count(), 0);
  const memberBots = await api(member, 'GET', `${base}/v1/bots`);
  assert.ok(memberBots.every((bot) => !['写作 Bot', '资料研究 Bot'].includes(bot.name)));
  const memberAdmin = await memberContext.newPage();
  await memberAdmin.goto(`${base}/admin/`);
  await memberAdmin.getByRole('heading', { name: '使用管理员账号进入管理后台' }).waitFor();
  await member.getByRole('button', { name: '打开菜单' }).click();
  await member.getByRole('button', { name: '退出', exact: true }).click();
  await memberAdmin.waitForURL(`${base}/admin/login`);
  await memberAdmin.getByRole('heading', { name: '登录管理后台' }).waitFor();
  console.log('PASS: member Web login, role navigation and Bot/credential isolation');
  console.log('PASS: logout synchronizes between the user and admin applications');
  assert.deepEqual(errors, [], 'No uncaught browser errors');
  console.log(`Screenshots: ${output}`);
} finally {
  await browser?.close();
  if (mcp) await new Promise((resolve) => mcp.close(resolve));
  for (const child of children) {
    child.kill('SIGTERM');
    await new Promise((resolve) => { if (child.exitCode !== null) resolve(); else child.once('exit', resolve); });
  }
  await rm(scratch, { recursive: true, force: true });
}
