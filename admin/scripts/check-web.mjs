import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import net from 'node:net';
import { mkdtemp, mkdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium, devices } from 'playwright';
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
async function checkMobileAccess(base, storageState) {
  for (const [device, paths, session] of [
    ['iPhone 13', ['/login', '/admin/login', '/']],
    ['Pixel 7', ['/conversations/example?turn=1', '/notifications/open/123', '/admin/'], storageState],
    ['iPad Pro 11 landscape', ['/', '/admin/users'], storageState],
    ['iPadOS desktop', ['/approvals', '/admin/login'], storageState],
  ]) {
    const context = await browser.newContext({ ...devices[device], storageState: session });
    if (device === 'iPadOS desktop') {
      await context.addInitScript(() => {
        Object.defineProperty(navigator, 'platform', { value: 'MacIntel' });
        Object.defineProperty(navigator, 'maxTouchPoints', { value: 5 });
      });
    }
    await applyPreviewPolicy(context);
    const requests = [];
    const tab = await context.newPage();
    tab.on('pageerror', error => errors.push(error.message));
    tab.on('request', request => {
      if (new URL(request.url()).pathname.startsWith('/v1/')) requests.push(request.url());
    });
    for (const path of paths) {
      await tab.goto(base + path);
      await tab.getByRole('heading', { level: 1, name: '请在电脑上打开 OpenFlow' }).waitFor();
      assert.equal(tab.url(), base + path);
      assert.equal(await tab.locator('form, button, a, link[rel="manifest"]').count(), 0);
      await noOverflow(tab, device + path);
    }
    assert.deepEqual(requests, [], device);
    assert.equal(await tab.evaluate(async () => (await navigator.serviceWorker.getRegistrations()).length), 0);
    await context.close();
  }
  console.log('PASS: phones and tablets stop before login, session requests and worker registration on both Web entries');
}
async function checkChatAvatars(page, tone) {
  const chat = page.getByLabel('对话消息');
  const user = chat.locator('.ws-message-user .ui-avatar-user');
  const assistant = chat.locator('.ws-message-bot .ws-avatar');
  await page.locator(`.ws-bot-pill .ws-avatar[data-tone="${tone}"]`).waitFor();
  await assistant.waitFor();
  await user.waitFor();
  await user.locator('img').evaluate(img => img.decode());
  assert.equal(await assistant.getAttribute('data-tone'), tone);
  assert.ok(await chat.locator('.ws-message').evaluateAll(rows => rows.every(row => {
    const content = row.querySelector('.ws-message-content').getBoundingClientRect();
    const avatar = row.querySelector('.ws-avatar, .ui-avatar-user').getBoundingClientRect();
    return row.classList.contains('ws-message-user') ? avatar.left > content.right : avatar.right < content.left;
  })));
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
  assert.equal(await page.title(), 'OpenFlow');
  await page.unroute('**/v1/setup/status');
  await page.getByRole('button', { name: '重试', exact: true }).click();
  await page.getByText('OpenFlow', { exact: true }).waitFor();
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.locator('html[data-theme="dark"]').waitFor();
  await page.emulateMedia({ colorScheme: 'light' });
  await page.locator('html[data-theme="light"]').waitFor();
  assert.equal(await page.title(), 'OpenFlow');
  await page.getByLabel('密码', { exact: true }).fill('admin-smoke-password');
  await page.getByLabel('确认密码', { exact: true }).fill('admin-smoke-password');
  await page.getByRole('button', { name: '保存并进入' }).click();
  await page.getByRole('heading', { name: '总览', exact: true }).waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.dataset.app), 'admin');
  await page.getByText('OpenFlow', { exact: true }).waitFor();
  assert.equal(await page.title(), 'OpenFlow');

  await page.getByText('实例服务', { exact: true }).waitFor();
  await page.getByRole('slider', { name: /Token 用量趋势/ }).waitFor();
  assert.equal(await page.getByText(/配置模型服务|当前账号用量|对话准备情况/).count(), 0);
  assert.equal(await page.getByRole('button', { name: '收起部署引导' }).count(), 0);
  await page.getByRole('link', { name: '模型', exact: true }).click();
  await page.getByRole('button', { name: '添加供应商', exact: true }).waitFor();
  console.log('PASS: initial setup recovers from a failed request and model configuration opens from navigation');
  await checkMobileAccess(base, await context.storageState());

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
  assert.equal(await page.locator('main').getByRole('combobox').count(), 0);
  console.log('PASS: editing a memory refreshes both search and the unfiltered list');

  await page.setViewportSize({ width: 1366, height: 768 });
  await page.goto(`${base}/bots`);
  await page.getByRole('link', { name: 'OpenFlow', exact: true }).waitFor();
  const assistantRows = page.getByRole('list', { name: '助手列表' }).getByRole('listitem');
  await page.getByRole('button', { name: '编辑 默认助手', exact: true }).click();
  const defaultEditor = page.getByRole('dialog', { name: '编辑助手 · 默认助手' });
  assert.equal(await defaultEditor.getByLabel('名称', { exact: true }).inputValue(), '默认助手');
  await defaultEditor.getByRole('button', { name: '取消' }).click();
  await closeDialog(page);
  for (const name of ['写作 Bot', '资料研究 Bot']) {
    if (name === '写作 Bot') await page.getByRole('link', { name: '新建助手', exact: true }).click();
    else await page.getByRole('button', { name: '新建助手', exact: true }).first().click();
    const dialog = page.getByRole('dialog', { name: '新建助手' });
    assert.equal(await dialog.getByText('从模板快速填写').count(), 0);
    assert.ok(await dialog.getByRole('radio', { name: '自动' }).isChecked());
    await page.getByLabel('名称', { exact: true }).fill(name);
    if (name === '写作 Bot') {
      await dialog.getByRole('radio', { name: '小猫' }).check();
      await dialog.getByRole('radio', { name: '樱花粉' }).check();
      assert.equal(await dialog.locator('.ws-clay-option .ws-avatar[data-tone="6"]').count(), 20);
      await page.route('**/v1/bots', route => route.fulfill({ status: 503, json: { detail: '保存失败' } }), { times: 1 });
      await dialog.getByRole('button', { name: '创建助手', exact: true }).click();
      const error = dialog.getByRole('alert');
      await error.waitFor();
      assert.ok(await error.evaluate(el => el.checkVisibility() && document.elementFromPoint(
        el.getBoundingClientRect().left + 12, el.getBoundingClientRect().bottom - 4,
      )?.closest('[role="alert"]') === el));
      assert.ok(await dialog.getByRole('radio', { name: '小猫' }).isChecked());
      assert.ok(await dialog.getByRole('radio', { name: '樱花粉' }).isChecked());
    }
    await page.getByRole('button', { name: '创建助手', exact: true }).click();
    await closeDialog(page);
    await page.locator("main").getByText(name, { exact: true }).waitFor();
    await page.getByRole('navigation', { name: '助手列表' }).getByRole('button', { name: new RegExp(name) }).waitFor();
    const row = assistantRows.filter({ hasText: name });
    assert.equal(await row.locator('.ws-avatar').getAttribute('data-tone'), name === '写作 Bot' ? '6' : '5');
    assert.equal(await row.locator('.ws-avatar').getAttribute('data-shape'), name === '写作 Bot' ? 'cat' : 'dome');
  }
  const writer = assistantRows.filter({ hasText: '写作 Bot' });
  for (const [avatar, tone] of [['自动', '3'], ['水滴', '2']]) {
    await writer.getByRole('button', { name: '更换头像' }).click();
    assert.equal(await page.getByLabel('名称', { exact: true }).inputValue(), '写作 Bot');
    if (avatar === '水滴') await page.getByRole('dialog').getByRole('radio', { name: '薄荷绿' }).check();
    await page.getByRole('dialog').getByRole('radio', { name: avatar, exact: true }).check();
    await page.getByRole('button', { name: '保存更改', exact: true }).click();
    await closeDialog(page);
    await writer.locator(`.ws-avatar[data-tone="${tone}"]`).waitFor();
  }
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.getByRole('link', { name: '新建群聊', exact: true }).click();
  await page.getByRole('textbox', { name: '群名' }).waitFor();
  await page.getByRole('button', { name: '取消', exact: true }).click();
  await page.getByRole('link', { name: '设置', exact: true }).click();
  await page.getByRole('link', { name: '账号与安全', exact: true }).click();
  await page.getByRole('button', { name: '更换头像', exact: true }).click();
  await page.getByRole('radio', { name: '人物 3' }).check();
  await page.getByRole('button', { name: '保存头像' }).click();
  await closeDialog(page);
  assert.equal((await api(page, 'GET', `${base}/v1/me`)).user.avatar, 'face:3');
  console.log('PASS: sidebar creation paths, assistant avatar edit and account avatar persistence');
  await page.getByRole('button', { name: '更换头像', exact: true }).click();
  const input = page.getByLabel('选择头像图片', { exact: true });
  await input.setInputFiles({ name: 'broken.png', mimeType: 'image/png', buffer: Buffer.from('invalid') });
  await page.getByRole('dialog').getByRole('alert').waitFor();
  assert.ok(await page.getByRole('radio', { name: '人物 3' }).isChecked());
  const png = await page.evaluate(() => {
    const canvas = document.createElement('canvas');
    canvas.width = 320;
    canvas.height = 160;
    canvas.getContext('2d').fillRect(0, 0, 160, 160);
    return canvas.toDataURL().split(',')[1];
  });
  await input.setInputFiles({ name: 'profile.png', mimeType: 'image/png', buffer: Buffer.from(png, 'base64') });
  const preview = page.getByAltText('头像预览');
  const beforeCrop = await preview.getAttribute('src');
  await page.getByRole('slider', { name: '左右调整' }).press('Home');
  assert.notEqual(await preview.getAttribute('src'), beforeCrop);
  await page.getByRole('button', { name: '保存头像' }).click();
  await closeDialog(page);
  await page.reload();
  const uploaded = page.locator('main .ui-avatar-user img');
  await uploaded.evaluate(img => img.decode());
  assert.deepEqual(await uploaded.evaluate(img => [img.naturalWidth, img.naturalHeight]), [128, 128]);
  console.log('PASS: invalid avatar recovery, image crop, upload and reload');
  const defaultMemory = await api(page, 'GET', `${base}/v1/memories`);
  const memoryBots = await api(page, 'GET', `${base}/v1/bots`);
  await page.goto(`${base}/memories`);
  const memoryFilter = page.getByRole('combobox', { name: '按助手筛选记忆' });
  await page.getByText('memory-check after', { exact: true }).waitFor();
  assert.equal(await memoryFilter.inputValue(), defaultMemory.bot_id);
  assert.deepEqual(await memoryFilter.locator('option').evaluateAll(options => options.map(o => o.value)), memoryBots.map(b => b.id));
  await memoryFilter.selectOption({ label: '写作 Bot' });
  await page.getByText('暂无长期记忆', { exact: true }).waitFor();
  await memoryFilter.selectOption(defaultMemory.bot_id);
  await page.getByText('memory-check after', { exact: true }).waitFor();
  console.log('PASS: memory filter hides for one assistant, selects the default and switches between real assistants');

  await page.goto(base);
  await page.getByRole('heading', { name: '开始一项工作' }).waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.dataset.app), 'workspace');
  assert.equal(await page.getByRole('link', { name: '用户', exact: true }).count(), 0);
  const botList = page.getByRole('navigation', { name: '助手列表' });
  await page.getByRole('button', { name: '搜索工作空间', exact: true }).click();
  await page.getByRole('textbox', { name: '搜索工作空间', exact: true }).fill('资料研究');
  const matches = page.getByRole('dialog', { name: '搜索工作空间' }).getByRole('option');
  await matches.filter({ hasText: '资料研究 Bot' }).waitFor();
  assert.equal(await matches.count(), 1);
  assert.equal(await botList.count(), 1);
  await page.getByRole('button', { name: '关闭搜索', exact: true }).click();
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
  await checkChatAvatars(page, '2');
  console.log('PASS: Bot search, live Bot list, details and keyboard send with a real attachment');

  await page.goto(`${base}/conversations`);
  await page.getByLabel('按助手筛选对话').selectOption({label: '写作 Bot'});
  await page.getByRole('button', { name: '新建对话', exact: true }).first().click();
  await page.getByRole('textbox', { name: '任务内容' }).fill('/echo web-smoke-response');
  assert.equal(await page.getByRole('dialog').count(), 0);
  await page.getByRole('button', { name: '开始对话', exact: true }).click();
  await page.getByLabel('对话消息').getByText('web-smoke-response', { exact: true }).waitFor();
  await page.reload();
  await page.getByLabel('对话消息').getByText('web-smoke-response', { exact: true }).waitFor();
  const chatUrl = page.url();
  await checkChatAvatars(page, '2');
  assert.equal((await api(page, 'GET', base + '/v1' + new URL(chatUrl).pathname)).bot_id, homeConversation.bot_id);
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
  await page.getByRole('button', { name: '粘贴配置', exact: true }).focus();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  assert.equal(await page.getByRole('button', { name: '手动配置', exact: true }).getAttribute('aria-pressed'), 'true');
  await page.getByLabel('名称', { exact: true }).fill('外部服务回归');
  await page.getByLabel('服务地址', { exact: true }).fill(`http://127.0.0.1:${mcp.address().port}/mcp`);
  await page.getByLabel('认证方式', { exact: true }).selectOption('header');
  await page.getByLabel('已保存的凭证', { exact: true }).selectOption('external_api_token');
  await page.getByRole('button', { name: '添加并连接', exact: true }).click();
  await closeDialog(page);
  await page.getByRole('article', { name: '外部服务回归' }).getByText('已连接 · 1 个工具').waitFor();
  assert.ok(authenticatedCalls > 0, 'MCP request must use the saved credential');
  console.log('PASS: encrypted credentials connect to an authenticated MCP service');

  const endpoint = `http://127.0.0.1:${mcp.address().port}/mcp`;
  const mcpDialog = page.getByRole('dialog');
  const callsBeforeImport = authenticatedCalls;
  await page.getByRole('button', { name: '添加服务', exact: true }).click();
  await mcpDialog.getByRole('textbox').fill(JSON.stringify({ mcpServers: {
    '项目进度': { url: endpoint, headers: { Authorization: 'Bearer smoke-private-token' } },
    '不完整的配置': { args: [] },
  } }));
  await mcpDialog.getByRole('button', { name: '解析配置' }).click();
  await mcpDialog.getByLabel('选择要添加的服务').selectOption('1');
  assert.ok(await mcpDialog.getByRole('button', { name: '添加并连接' }).isDisabled());
  await mcpDialog.getByLabel('选择要添加的服务').selectOption('0');
  assert.equal(authenticatedCalls, callsBeforeImport);
  await mcpDialog.getByRole('button', { name: '添加并连接' }).click();
  await closeDialog(page);
  await page.getByRole('article', { name: '项目进度' }).getByText('已连接 · 1 个工具').waitFor();
  assert.equal(authenticatedCalls, callsBeforeImport * 2);
  const importedServers = await api(page, 'GET', `${base}/v1/mcp/servers`);
  assert.ok(!JSON.stringify(importedServers).includes('smoke-private-token'));

  await page.getByRole('button', { name: '添加服务', exact: true }).click();
  await mcpDialog.getByRole('button', { name: '通过链接' }).click();
  await mcpDialog.getByLabel('服务地址').fill(endpoint);
  await mcpDialog.getByRole('button', { name: '添加并连接' }).click();
  await closeDialog(page);
  const byLink = page.getByRole('article', { name: '127.0.0.1' });
  await byLink.getByText('连接失败').waitFor();
  await byLink.getByRole('button', { name: '编辑' }).click();
  await mcpDialog.getByLabel('认证方式').selectOption('bearer');
  await mcpDialog.getByLabel('访问令牌').fill('smoke-private-token');
  await mcpDialog.getByRole('button', { name: '保存并连接' }).click();
  await closeDialog(page);
  await byLink.getByText('已连接 · 1 个工具').waitFor();
  assert.equal((await api(page, 'GET', `${base}/v1/mcp/servers`)).length, importedServers.length + 1);
  console.log('PASS: MCP JSON import, preview, link, failed connection and in-place repair');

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
  const avatar = phone.getByRole('radio', { name: '圆顶' });
  await avatar.tap();
  assert.ok(await avatar.isChecked());
  const bounds = await phone.getByRole('dialog').boundingBox();
  assert.ok(bounds.x >= 0 && bounds.x + bounds.width <= 390);
  await phone.keyboard.press('Escape');
  await phone.screenshot({ path: path.join(output, 'mobile-bots.png'), fullPage: true, animations: 'disabled' });
  await phone.goto(chatUrl);
  await phone.getByLabel('对话消息').getByText('web-smoke-response', { exact: true }).waitFor();
  await checkChatAvatars(phone, '2');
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
  console.log('PASS: narrow desktop touch navigation, scroll locking and form dialogs');
  console.log('PASS: animated panels restore focus; reduced motion disables animations and releases scroll lock');

  const workspacePaths = ['/', '/bots', '/conversations', '/connections/credentials', '/connections', '/account', '/settings', '/jobs', '/files', '/memories', '/skills', '/jobs/runs', '/snapshots', '/webhooks', '/hooks', '/devices'];
  const adminPaths = ['/admin/', '/admin/users', '/admin/models'];
  let totalChecked = 0;
  for (const width of [320, 390, 768, 1440]) {
    await page.setViewportSize({ width, height: 1000 });
    const routes = width >= 1024 ? [...workspacePaths, ...adminPaths] : [...workspacePaths, '/admin/'];
    for (const route of routes) {
      await page.goto(`${base}${route}`);
      await page.locator('main h1').waitFor();
      await page.locator('.skeleton').last().waitFor({ state: 'hidden', timeout: 20000 });
      assert.equal(await page.locator('h1:visible').count(), 1, `${route} at ${width}px needs one visible page title`);
      if (width >= 1366 && ['/jobs', '/jobs/runs'].includes(route)) {
        const heading = page.locator('main h1');
        assert.ok(await heading.evaluate(el => {
          const active = el.closest('a[aria-current="page"]');
          const other = active?.closest('nav')?.querySelector('a:not([aria-current])');
          return other && getComputedStyle(el).fontSize === getComputedStyle(other).fontSize;
        }), `${route} 的一级标题应为当前标签，字号与其他标签一致`);
        if (route === '/jobs') {
          const create = page.locator('main header').getByRole('button', { name: '新建任务' });
          await create.press('Enter');
          const field = page.getByRole('dialog').getByRole('textbox', { name: '名称', exact: true });
          await field.and(page.locator(':focus')).waitFor();
          await page.keyboard.press('Escape');
          await closeDialog(page);
          await create.and(page.locator(':focus')).waitFor();
        }
      }
      if (width < 1024 && route === '/admin/') {
        await page.getByRole('heading', { name: '在桌面端打开管理后台' }).waitFor();
        await page.getByRole('button', { name: '退出登录' }).waitFor();
        assert.equal(await page.getByRole('link').count(), 0);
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
  await member.getByRole('link', { name: '设置', exact: true }).click();
  await member.getByRole('button', { name: '退出登录', exact: true }).click();
  const logout = member.getByRole('dialog', { name: '退出登录？' });
  await logout.waitFor();
  await memberAdmin.getByRole('heading', { name: '使用管理员账号进入管理后台' }).waitFor();
  await logout.getByRole('button', { name: '退出登录', exact: true }).click();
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
