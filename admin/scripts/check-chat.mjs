import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import path from 'node:path';

export async function applyPreviewPolicy(context) {
  if (!process.env.WEB_TEST_PREVIEW) return;
  await context.grantPermissions(['local-network-access']);
  const nginx = await readFile(new URL('../nginx.conf', import.meta.url), 'utf8');
  const policy = nginx.match(/add_header Content-Security-Policy "([^"]+)"/)?.[1];
  assert.ok(policy, 'Production CSP must be configured');
  await context.route('**/*', async (route) => {
    if (route.request().resourceType() !== 'document') return route.continue();
    const response = await route.fetch();
    await route.fulfill({ response, headers: { ...response.headers(), 'content-security-policy': policy } });
  });
}

export async function checkChat({ context, base, api, output, errors }) {
  const page = await context.newPage();
  page.on('pageerror', (error) => errors.push(error.message));
  await page.goto(base);
  await page.getByRole('heading', { name: '开始一项工作' }).waitFor();
  const conversation = await api(page, 'POST', `${base}/v1/conversations`, { title: '消息与交互回归' });
  const route = `${base}/conversations/${conversation.id}`;
  const turns = `**/v1/conversations/${conversation.id}/turns`;
  const messages = `**/v1/conversations/${conversation.id}/messages?*`;
  const box = () => page.getByRole('textbox', { name: '消息内容' });
  const send = () => page.getByRole('button', { name: '发送', exact: true });
  async function reply(text, expected) {
    await box().fill(text);
    await send().click();
    await page.getByLabel('对话消息').getByText(expected, { exact: true }).waitFor();
  }
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  await page.route(messages, async (request) => { await gate; await request.continue(); });
  await page.goto(route);
  await page.getByRole('status', { name: '正在读取消息', exact: true }).waitFor();
  await box().fill('loading must block send');
  assert.ok(await send().isDisabled());
  release();
  await page.getByRole('status', { name: '正在读取消息', exact: true }).waitFor({ state: 'hidden' });
  await page.unroute(messages);

  let attempts = [];
  await page.route(turns, async (request) => {
    attempts.push(request.request().postDataJSON().client_msg_id);
    await request.fulfill({ status: 503, contentType: 'application/json', body: JSON.stringify({ detail: '模拟发送失败' }) });
  });
  await box().fill('/echo retry-success');
  await send().click();
  const retry = page.getByRole('button',{name:'重试上条'});
  await retry.waitFor();
  assert.match(await page.locator('.ws-unsent').innerText(), /\/echo retry-success/);
  await page.unroute(turns);
  const retryRequest = page.waitForRequest((request) => request.url().endsWith(`/conversations/${conversation.id}/turns`) && request.method() === 'POST');
  await retry.click();
  assert.equal((await retryRequest).postDataJSON().client_msg_id, attempts[0]);
  await page.getByLabel('对话消息').getByText('retry-success', { exact: true }).waitFor();
  console.log('PASS: loading blocks early send; failed send preserves draft and retries idempotently');

  await box().fill(`/echo ${'stream-chunk '.repeat(800)}`);
  await send().click();
  await page.waitForFunction(() => [...document.querySelectorAll('.ws-message[aria-busy="true"] .transcript-md')].some((element) => element.textContent.includes('stream-chunk')));
  await box().fill('下一条草稿');
  assert.equal(await box().inputValue(),'下一条草稿');
  assert.equal(await page.getByRole('button', { name: '排到后面' }).count(), 0, 'The feature is disabled in the legacy chat suite');
  await page.getByLabel('对话选项', { exact: true }).click();
  await page.getByRole('button', { name: '停止任务', exact: true }).click();
  await page.getByText('已停止生成', { exact: true }).waitFor();
  await page.getByRole('button', { name: '停止', exact: true }).waitFor({ state: 'hidden' });
  await page.reload();
  assert.equal(await box().inputValue(),'下一条草稿');
  await box().fill('');
  await page.getByText('已停止生成', { exact: true }).waitFor();
  const saved = await api(page, 'GET', `${base}/v1/conversations/${conversation.id}/messages`);
  const turnId = saved.messages.at(-1).turn_id;
  const turn = await api(page, 'GET', `${base}/v1/turns/${turnId}`);
  assert.equal(turn.status, 'cancelled');
  for (const [status, text] of [['failed', '模拟模型失败'], ['interrupted', '回复已中断']]) {
    await page.route(`**/v1/turns/${turnId}`, (request) => request.fulfill({ json: { ...turn, status, error: status === 'failed' ? text : null } }));
    await page.reload();
    await page.getByText(text, { exact: true }).waitFor();
    assert.equal(await page.getByRole('button', { name: '停止', exact: true }).count(), 0);
    assert.equal(await page.locator('.ws-turn-progress button').count(),0);
    if (status === 'failed') {
      const menu=page.getByLabel('对话选项',{exact:true});
      const edit=page.getByRole('button',{name:'编辑原消息',exact:true});
      await box().fill('先保留这条草稿');
      await menu.click();
      assert.equal(await edit.count(),0);
      await page.keyboard.press('Escape');
      assert.equal(await box().inputValue(),'先保留这条草稿');
      await box().fill('');
      await menu.click();
      await edit.click();
      assert.equal(await box().inputValue(),saved.messages.find(m=>m.turn_id===turnId && m.role==='user').content);
      assert.ok(await box().evaluate(element=>document.activeElement===element));
      await box().fill('');
    }
    await page.unroute(`**/v1/turns/${turnId}`);
  }
  const resume = page.getByRole('button', { name: '继续执行', exact: true });
  assert.equal(await resume.count(), 0);
  let resumed = false;
  const releaseResume = Promise.withResolvers();
  await page.route(`**/v1/turns/${turnId}`, (route) => route.fulfill({
    json: resumed ? turn : { ...turn, status: 'interrupted', can_resume: true },
  }));
  await page.route(`**/v1/turns/${turnId}/resume`, async (route) => {
    assert.equal(route.request().method(), 'POST');
    await releaseResume.promise;
    resumed = true;
    return route.fulfill({ json: turn });
  });
  await page.reload();
  await page.getByText('回复已中断',{exact:true}).waitFor();
  assert.equal(await resume.count(),0);
  await box().fill('继续');
  const requestResume=page.waitForRequest(r=>r.url().endsWith('/turns/'+turnId+'/resume'));
  await send().click();
  await requestResume;
  await box().fill('保留未发送的输入');
  releaseResume.resolve();
  await page.getByText('已停止生成',{exact:true}).waitFor();
  assert.ok(resumed);
  assert.equal(await box().inputValue(), '保留未发送的输入');
  await page.unroute(`**/v1/turns/${turnId}/resume`);
  await page.unroute(`**/v1/turns/${turnId}`);
  await page.reload();
  await page.getByText('已停止生成', { exact: true }).waitFor();
  console.log('PASS: real streaming deltas, stop, reload recovery, failure and interruption states');

  const markdown = '# 消息标题\n\n**重点** 与 [链接](https://example.com)\n\n```js\nconst answer = 42;\n```\n\n| 项目 | 结果 |\n| --- | --- |\n| 测试 | 通过 |';
  await box().fill(`/reason ${markdown}`);
  await send().click();
  const transcript = page.getByLabel('对话消息');
  await transcript.getByRole('heading', { name: '消息标题', exact: true }).waitFor();
  await transcript.getByText('思考过程', { exact: true }).click();
  await transcript.getByText('mock reasoning', { exact: true }).waitFor();
  assert.equal(await transcript.getByRole('table').count(), 1);
  assert.equal(await transcript.getByRole('link', { name: '链接', exact: true }).getAttribute('target'), '_blank');
  await context.grantPermissions(['clipboard-read', 'clipboard-write', ...(process.env.WEB_TEST_PREVIEW ? ['local-network-access'] : [])]);
  await transcript.getByRole('button', { name: '复制回复' }).last().click();
  assert.equal(await page.evaluate(() => navigator.clipboard.readText()), markdown);
  await page.route(messages, async (request) => {
    const response = await request.fetch();
    const snapshot = await response.json();
    for (const message of snapshot.messages) if (message.reasoning?.length) message.reasoning.push({ type: 'thinking', thinking: 'provider thinking', signature: 'opaque-signature' }, { type: 'redacted_thinking', data: 'opaque-redacted-data' });
    await request.fulfill({ json: snapshot });
  });
  await page.reload();
  await transcript.getByText('思考过程', { exact: true }).click();
  await transcript.getByText('provider thinking', { exact: false }).waitFor();
  assert.equal(await page.getByText('opaque-signature', { exact: false }).count(), 0);
  assert.equal(await page.getByText('opaque-redacted-data', { exact: false }).count(), 0);
  await page.unroute(messages);

  await reply('/ask 选择一个发布环境|测试环境|生产环境', '选择一个发布环境');
  const action = page.getByRole('region', { name: '需要你回答' });
  assert.equal(await action.getByRole('textbox').count(), 0);
  assert.ok(await action.getByRole('button', { name: '提交回答' }).isDisabled());
  await action.getByRole('radio', { name: '测试环境', exact: true }).check();
  await action.getByRole('button', { name: '提交回答', exact: true }).click();
  await action.waitFor({ state: 'hidden' });
  await page.getByRole('button',{name:'停止',exact:true}).waitFor({state:'hidden'});
  const questions = { questions: [{ question: '选择渠道', options: ['Web', '邮件'], multi_select: true }, { question: '补充说明' }], allow_skip: false };
  await box().fill(`/ask-multi ${JSON.stringify(questions)}`);
  await send().click();
  await action.getByRole('checkbox', { name: 'Web', exact: true }).check();
  await action.getByRole('checkbox', { name: '邮件', exact: true }).check();
  await action.getByRole('button', { name: '下一题' }).click();
  await action.getByRole('textbox', { name: '补充说明', exact: true }).fill('周五发布');
  await action.getByRole('button', { name: '上一题' }).click();
  assert.ok(await action.getByRole('checkbox', { name: '邮件', exact: true }).isChecked());
  await action.getByRole('button', { name: '下一题' }).click();
  assert.equal(await action.getByRole('textbox', { name: '补充说明' }).inputValue(), '周五发布');
  assert.equal(await action.getByRole('button', { name: /跳过/ }).count(), 0);
  await action.getByRole('button', { name: '提交回答', exact: true }).click();
  await action.waitFor({ state: 'hidden' });
  await page.getByRole('button',{name:'停止',exact:true}).waitFor({state:'hidden'});
  const approvals = await api(page, 'GET', `${base}/v1/approvals?status=all`);
  assert.ok(approvals.some((item) => item.answer?.startsWith('{') && JSON.stringify(JSON.parse(item.answer).answers) === JSON.stringify([['Web', '邮件'], '周五发布'])));
  await box().fill('/shell rm -rf /tmp/wency-never-execute');
  await send().click();
  const confirmation = page.getByRole('region', { name: '需要你确认' });
  await confirmation.getByRole('button', { name: '拒绝', exact: true }).click();
  await confirmation.waitFor({ state: 'hidden' });
  await page.getByRole('button',{name:'停止',exact:true}).waitFor({state:'hidden'});
  assert.equal(await page.getByText('正在调用', { exact: true }).count(), 0);
  console.log('PASS: Markdown, code, tables, reasoning, clipboard, questions and denied tool approval');

  const token = await page.evaluate(() => localStorage.getItem('wency.console.token'));
  async function upload(name, mime, buffer) {
    const response = await page.request.post(`${base}/v1/files`, { headers: { authorization: `Bearer ${token}` }, multipart: { file: { name, mimeType: mime, buffer } } });
    assert.ok(response.ok(), await response.text());
    return response.json();
  }
  const image = await upload('preview.png', 'image/png', Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jKYoAAAAASUVORK5CYII=', 'base64'));
  const document = await upload('preview.txt', 'text/plain', Buffer.from('这是可预览的文件正文。'));
  const wav = Buffer.alloc(1644);
  wav.write('RIFF'); wav.writeUInt32LE(1636, 4); wav.write('WAVEfmt ', 8); wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22); wav.writeUInt32LE(8000, 24); wav.writeUInt32LE(16000, 28); wav.writeUInt16LE(2, 32); wav.writeUInt16LE(16, 34); wav.write('data', 36); wav.writeUInt32LE(1600, 40);
  const audio = await upload('preview.wav', 'audio/wav', wav);
  const videoBytes = await page.evaluate(async () => {
    const canvas = document.createElement('canvas'); canvas.width = 64; canvas.height = 64;
    const painter = canvas.getContext('2d'); painter.fillStyle = '#5267e8'; painter.fillRect(0, 0, 64, 64);
    const stream = canvas.captureStream(10);
    const recorder = new MediaRecorder(stream, { mimeType: 'video/webm' });
    const chunks = [];
    recorder.ondataavailable = (event) => chunks.push(event.data);
    const complete = new Promise((resolve) => { recorder.onstop = resolve; });
    recorder.start();
    let frame = 0;
    const paint = setInterval(() => { painter.fillStyle = frame++ % 2 ? '#5267e8' : '#4054cb'; painter.fillRect(0, 0, 64, 64); }, 40);
    await new Promise((resolve) => setTimeout(resolve, 400));
    clearInterval(paint); recorder.stop(); await complete;
    for (const track of stream.getTracks()) track.stop();
    return [...new Uint8Array(await new Blob(chunks).arrayBuffer())];
  });
  const video = await upload('preview.webm', 'video/webm', Buffer.from(videoBytes));
  await api(page, 'POST', `${base}/v1/conversations/${conversation.id}/turns`, { text: '/echo media-ready', attachments: [image.id, document.id, audio.id, video.id], client_msg_id: crypto.randomUUID() });
  const imagePreview = transcript.getByRole('img', { name: 'preview.png', exact: true });
  await imagePreview.waitFor();
  await page.waitForFunction(() => document.querySelector('img[alt="preview.png"]')?.naturalWidth > 0);
  await transcript.getByRole('button', { name: '放大 preview.png' }).click();
  await page.getByRole('dialog', { name: 'preview.png' }).waitFor();
  await page.keyboard.press('Escape');
  await page.locator('.ws-file-card').filter({ has: page.getByRole('button', { name: 'preview.txt', exact: true }) }).getByRole('button', { name: '预览文本' }).click();
  await page.getByRole('dialog', { name: 'preview.txt' }).getByText('这是可预览的文件正文。', { exact: true }).waitFor();
  await page.keyboard.press('Escape');
  for (const name of ['preview.wav', 'preview.webm']) {
    await page.locator('.ws-file-card').filter({ has: page.getByRole('button', { name, exact: true }) }).getByRole('button', { name: '播放预览' }).click();
  }
  await page.waitForFunction(() => document.querySelector('audio')?.readyState >= 1 && document.querySelector('video')?.readyState >= 1);
  const downloadEvent = page.waitForEvent('download');
  await transcript.getByRole('button', { name: 'preview.txt', exact: true }).click();
  assert.equal((await downloadEvent).suggestedFilename(), 'preview.txt');
  await page.getByRole('button', { name: '停止', exact: true }).waitFor({ state: 'hidden' });
  console.log('PASS: authenticated image preview, audio/video controls, document preview and download');

  let syncFails = true;
  await page.route(messages, (request) => syncFails ? request.fulfill({ status: 503, json: { detail: '模拟同步中断' } }) : request.continue());
  await page.getByText('模拟同步中断', { exact: true }).waitFor();
  await box().fill('保留这个草稿');
  assert.ok(await send().isDisabled());
  syncFails = false;
  await page.getByText('模拟同步中断', { exact: true }).waitFor({ state: 'hidden' });
  assert.equal(await box().inputValue(), '保留这个草稿');
  await page.unroute(messages);
  await page.addInitScript(() => {
    const Native = window.WebSocket;
    window.__chatTestSockets = [];
    window.WebSocket = class extends Native { constructor(...args) { super(...args); window.__chatTestSockets.push(this); } };
  });
  await page.reload();
  await page.waitForFunction(() => window.__chatTestSockets?.some((socket) => socket.url.includes('/v1/stream') && socket.readyState === WebSocket.OPEN));
  await page.evaluate(() => window.__chatTestSockets.filter((socket) => socket.url.includes('/v1/stream') && socket.readyState === WebSocket.OPEN).forEach((socket) => socket.close()));
  await page.getByText('正在恢复实时连接，消息持续同步中。', { exact: true }).waitFor();
  await page.getByText('正在恢复实时连接，消息持续同步中。', { exact: true }).waitFor({ state: 'hidden' });
  await reply('/echo reconnected-once', 'reconnected-once');
  assert.equal(await transcript.getByText('reconnected-once', { exact: true }).count(), 1);
  await page.screenshot({ path: path.join(output, 'chat-rich-messages.png'), animations: 'disabled' });
  console.log('PASS: sync failure recovers without losing drafts; WebSocket reconnects without duplicate replies');

  const mobile = await context.browser().newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, storageState: await context.storageState() });
  const phone = await mobile.newPage();
  phone.on('pageerror', (error) => errors.push(error.message));
  await phone.goto(route);
  await phone.getByLabel('对话消息').getByRole('img', { name: 'preview.png', exact: true }).waitFor();
  for (const width of [320, 390]) {
    await phone.setViewportSize({ width, height: 844 });
    assert.ok(await phone.locator('.ws-chat-scroll').evaluate((element) => element.scrollWidth <= element.clientWidth + 1), `Rich messages must fit ${width}px`);
  }
  await api(page, 'POST', `${base}/v1/conversations/${conversation.id}/turns`, { text: '/ask 手机确认一下方向|保持简洁|增加细节', client_msg_id: crypto.randomUUID() });
  const phoneAction = phone.getByRole('region', { name: '需要你回答' });
  const concise = phoneAction.getByRole('radio', { name: '保持简洁', exact: true });
  await concise.tap();
  assert.ok(await concise.isChecked());
  assert.ok((await phoneAction.boundingBox()).height < 200);
  assert.ok(await phoneAction.locator('label, button').evaluateAll(nodes =>
    nodes.every(node => node.offsetHeight >= 44 && node.offsetWidth >= 44)));
  await phone.screenshot({ path: path.join(output, 'chat-pending-mobile.png'), animations: 'disabled' });
  await phoneAction.getByRole('button', { name: '提交回答', exact: true }).click();
  await phoneAction.waitFor({ state: 'hidden' });
  await mobile.close();
  console.log('PASS: rich messages and inline questions fit small touch screens');

  const history = await api(page, 'POST', `${base}/v1/conversations`, { title: '分页与滚动回归' });
  for (let index = 0; index < 104; index++) await api(page, 'POST', `${base}/v1/conversations/${history.id}/turns`, { text: `/echo history-answer-${index}`, client_msg_id: crypto.randomUUID() });
  await page.goto(`${base}/conversations/${history.id}`);
  await page.getByRole('button', { name: '加载更早的消息' }).waitFor();
  assert.equal(await transcript.getByText('history-answer-0', { exact: true }).count(), 0);
  await page.getByRole('button', { name: '加载更早的消息' }).click();
  await transcript.getByText('history-answer-0', { exact: true }).waitFor();
  await page.locator('.ws-chat-scroll').evaluate((element) => { element.scrollTop = 0; });
  await api(page, 'POST', `${base}/v1/conversations/${history.id}/turns`, { text: '/echo history-latest', client_msg_id: crypto.randomUUID() });
  await page.getByRole('button', { name: '回到最新消息' }).waitFor();
  assert.ok(await page.locator('.ws-chat-scroll').evaluate((element) => element.scrollTop < 150), 'New messages must not pull a reader away from history');
  assert.equal(await transcript.getByText('history-answer-0', { exact: true }).count(), 1);
  await page.getByRole('button', { name: '回到最新消息' }).click();
  await transcript.getByText('history-latest', { exact: true }).waitFor();
  assert.ok(await page.locator('.ws-chat-scroll').evaluate((element) => element.scrollHeight - element.scrollTop - element.clientHeight < 80));
  await page.screenshot({ path: path.join(output, 'chat-history.png'), animations: 'disabled' });
  console.log('PASS: history pagination survives the 200-message window and preserves reading position');
  const options = page.locator('summary[aria-label="对话选项"]');
  for (const format of ['Markdown', 'JSON']) {
    await options.click();
    await page.getByRole('button', { name: '导出对话', exact: true }).click();
    const exported = page.waitForEvent('download');
    await page.getByRole('dialog', { name: '导出对话' }).getByRole('button', { name: new RegExp('^' + format) }).click();
    const download = await exported;
    const body = await readFile(await download.path(), 'utf8');
    assert.ok(body.includes('history-answer-0') && body.includes('history-latest'), 'Exports must contain all history, including unloaded messages');
    if (format === 'JSON') assert.equal(JSON.parse(body).conversation.id, history.id);
  }
  await options.click();
  await page.getByRole('button', { name: '删除对话', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: '取消', exact: true }).click();
  assert.equal(new URL(page.url()).pathname, `/conversations/${history.id}`);
  assert.ok(await options.evaluate(el => document.activeElement === el));
  await options.click();
  await page.getByRole('button', { name: '删除对话', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: '删除', exact: true }).click();
  await page.waitForURL(`${base}/conversations`);
  await page.getByRole('link', { name: '分页与滚动回归', exact: true }).waitFor({ state: 'hidden' });
  const deleted = await page.request.get(`${base}/v1/conversations/${history.id}`, { headers: { authorization: `Bearer ${token}` } });
  assert.equal(deleted.status(), 404);
  console.log('PASS: full Markdown/JSON export and confirmed deletion; cancelling deletion preserves history');

  await page.goto(base);
  await page.getByRole('heading', { name: '开始一项工作' }).waitFor();
  const homeRequests = [];
  await page.route('**/v1/conversations/*/turns', async (request) => {
    homeRequests.push(request.request().postDataJSON().client_msg_id);
    await request.fetch();
    await request.fulfill({ status: 503, json: { detail: '模拟回执丢失' } });
  });
  await page.getByRole('textbox', { name: '任务内容' }).fill('/echo home-ack-once');
  await page.getByRole('button', { name: '开始对话', exact: true }).click();
  await transcript.getByText('home-ack-once', { exact: true }).waitFor();
  await page.waitForFunction(() => !Object.keys(localStorage).some(key =>
    key.startsWith("wency.draft.v2:") && JSON.parse(localStorage.getItem(key))?.pending?.text === "/echo home-ack-once"));
  await page.waitForFunction(() => document.querySelector('textarea[aria-label="消息内容"]')?.value === '');
  assert.equal(homeRequests.length, 1);
  assert.ok(homeRequests[0]);
  await page.unroute('**/v1/conversations/*/turns');
  assert.equal(await page.getByRole("button",{name:"重试上条"}).count(),0);
  assert.equal(await transcript.getByText('home-ack-once', { exact: true }).count(), 1);
  console.log('PASS: a lost acknowledgement from the home page does not duplicate the submitted message');
  await page.close();
}
