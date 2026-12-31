import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { button, capture, field, fixture, gate, until, visible } from './upgrade-fixture.mjs';

const short = { width: 320, height: 620 };

async function checkTargets(...locators) {
  for (const locator of locators) {
    await locator.waitFor();
    const [width, height, name] = await locator.evaluate(el => [el.offsetWidth, el.offsetHeight, el.getAttribute('aria-label') || el.innerText]);
    assert.ok(width >= 44 && height >= 44, `${name} 的点击区域为 ${width} × ${height}`);
  }
}

async function preferences(ctx) {
  const { request, page } = ctx;
  await request('/settings', { values: { approval_enabled: false, approval_mode: 'strict' } }, { method: 'PUT' });
  const tab = await page('/settings', true, false, ctx.alice, short);
  const policy = tab.getByLabel('审批模式');
  const save = button(tab, '保存偏好');
  assert.equal(await policy.inputValue(), 'off');
  assert.equal(await tab.getByRole('switch', { name: '启用审批' }).count(), 0);
  assert.equal(await tab.locator('input[type=password]').count(), 0);
  assert.ok(await save.isDisabled());
  await checkTargets(policy, save);
  await capture(ctx, tab, 'ui-settings');
  await policy.evaluate(el => el.scrollIntoView({ block: 'center' }));
  await capture(ctx, tab, 'ui-approval');
  const prompt = tab.getByLabel('系统提示词');
  const reply = gate();
  const writes = [];
  await tab.route('**/v1/settings', async route => {
    if (route.request().method() !== 'PUT') return route.continue();
    writes.push(route.request().postDataJSON().values);
    if (writes.length === 1) await reply.hold();
    await route.continue();
  });
  await prompt.fill('首次提交');
  await save.click();
  try {
    await until(() => writes.length === 1, 'settings save started');
    await prompt.fill('保存期间继续编辑');
  } finally {
    reply.release();
  }
  await visible(tab, '系统提示词已保存');
  assert.equal(await prompt.inputValue(), '保存期间继续编辑');
  assert.ok(await save.isEnabled());
  assert.deepEqual(writes, [{ system_prompt: '首次提交' }]);
  assert.equal((await request('/settings')).approval_mode, 'strict');
  for (const mode of ['smart', 'off']) {
    await policy.selectOption(mode);
    const result = tab.waitForResponse(r => r.url().endsWith('/v1/settings') && r.request().method() === 'PUT');
    await save.click();
    const settings = await (await result).json();
    assert.equal(settings.approval_mode, mode);
    assert.equal(settings.approval_enabled, mode !== 'off');
    assert.equal(settings.system_prompt, '保存期间继续编辑');
    await tab.reload();
    assert.equal(await policy.inputValue(), mode);
  }
  assert.equal(writes.length, 3);
  const budget = tab.getByLabel('每日 token 预算', { exact: true });
  const saveBudget = async value => {
    await budget.fill(String(value));
    const response = tab.waitForResponse(r => r.url().endsWith('/v1/settings') && r.request().method() === 'PUT');
    await save.tap();
    assert.equal((await (await response).json()).daily_token_budget, value);
    assert.deepEqual(writes.at(-1), { daily_token_budget: value });
    await until(() => save.isDisabled(), 'budget saved');
  };
  await saveBudget(2000);
  await budget.fill('');
  assert.equal(await budget.inputValue(), '');
  await save.tap();
  await visible(tab, '请填写每日 token 预算');
  assert.ok(await budget.evaluate(el => el === document.activeElement && el.getAttribute('aria-invalid') === 'true'));
  await budget.fill('0.5');
  await save.tap();
  assert.ok(await budget.evaluate(el => el.validity.stepMismatch));
  assert.equal(writes.length, 4);
  assert.equal((await request('/settings')).daily_token_budget, 2000);
  await saveBudget(0);
  await visible(tab, '已取消每日 token 上限');
  assert.equal((await request('/settings')).daily_token_budget, 0);
  await tab.locator('main').getByRole('link', { name: '账号与安全', exact: true }).click();
  let passwords = 0;
  tab.on('request', req => { if (req.url().endsWith('/auth/password')) passwords++; });
  for (const [field, value] of [['当前密码', 'current1'], ['新密码', 'password2'], ['确认新密码', 'password3']]) {
    await tab.getByLabel(field, { exact: true }).fill(value);
  }
  await button(tab, '更新密码').click();
  await visible(tab, '请再次输入相同的密码');
  assert.equal(passwords, 0);
  assert.ok(await tab.getByLabel('确认新密码', { exact: true }).evaluate(el => el === document.activeElement && el.getAttribute('aria-invalid') === 'true'));
  await tab.close();
}

async function password(ctx) {
  const { request, page, owner } = ctx;
  const username = 'PasswordScope';
  const current = randomUUID();
  const next = randomUUID();
  await request('/users', { name: username, password: current }, owner);
  const user = await request('/auth/login', { username, password: current });
  await request('/settings', { values: { approval_mode: 'off', approval_enabled: true, system_prompt: '保持原样' } }, { token: user.token, method: 'PUT' });
  const tab = await page('/settings', false, false, user);
  assert.equal(await tab.getByLabel('审批模式').inputValue(), 'off');
  const writes = [];
  tab.on('request', req => {
    if (req.method() !== 'GET' && /\/v1\/(settings|auth\/password)$/.test(req.url())) writes.push(new URL(req.url()).pathname);
  });
  await tab.locator('main').getByRole('link', { name: '账号与安全' }).click();
  for (const [label, value] of [['当前密码', current], ['新密码', next], ['确认新密码', next]]) {
    await tab.getByLabel(label, { exact: true }).fill(value);
  }
  await button(tab, '更新密码').click();
  await visible(tab, '密码已更新');
  assert.deepEqual(writes, ['/v1/auth/password']);
  assert.deepEqual(await tab.locator('main input[type=password]').evaluateAll(inputs => inputs.map(i => i.value)), ['', '', '']);
  const fresh = await request('/auth/login', { username, password: next });
  const saved = await request('/settings', undefined, fresh);
  assert.equal(saved.system_prompt, '保持原样');
  assert.equal(saved.approval_enabled, true);
  assert.equal(saved.approval_mode, 'off');
  await tab.close();
}

async function roles(ctx) {
  const { request, page, owner, bob } = ctx;
  const tab = await page('/admin/users', false, false, owner);
  const change = button(tab, '更改 Beta 的角色');
  const dialog = tab.getByRole('dialog', { name: '更改角色' });
  const role = async () => (await request('/users', undefined, owner)).users.find(u => u.id === bob.user_id).role;
  const writes = [];
  tab.on('request', req => {
    if (req.method() === 'PATCH' && req.url().includes('/v1/users/')) writes.push(req.postDataJSON());
  });
  await change.click();
  await visible(dialog, '普通用户 → 管理员');
  await visible(dialog, 'Beta');
  await capture(ctx, tab, 'ui-role');
  await button(dialog, '取消').click();
  assert.equal(await role(), 'user');
  assert.deepEqual(writes, []);
  assert.ok(await tab.locator('tbody tr').filter({ hasText: '当前用户' }).getByRole('button', { name: /更改.*角色/ }).isDisabled());
  await tab.route('**/v1/users/' + bob.user_id, route => route.fulfill({ status: 503, json: { detail: '暂时无法更改角色' } }), { times: 1 });
  await change.click();
  await button(dialog, '设为管理员').click();
  await visible(dialog, '暂时无法更改角色');
  await visible(dialog, '普通用户 → 管理员');
  assert.equal(await role(), 'user');
  assert.deepEqual(writes.splice(0), [{ role: 'admin' }]);
  const usage = async (screen, account) => {
    const card = screen.locator('main .card').filter({ hasText: '当前账号用量与活动' });
    const { user } = await request('/me', undefined, account);
    const { conversations } = await request('/metrics', undefined, account);
    await visible(card, user.name);
    await visible(card.getByText('对话数', { exact: true }).locator('..'), String(conversations));
    return conversations;
  };
  let promoted;
  for (const [label, target] of [['设为管理员', 'admin'], ['改为普通用户', 'user']]) {
    if (target === 'user') {
      await change.click();
    }
    const changed = tab.waitForResponse(r => r.url().endsWith('/v1/users/' + bob.user_id) && r.request().method() === 'PATCH');
    await button(dialog, label).click();
    assert.ok((await changed).ok());
    await dialog.waitFor({ state: 'hidden' });
    assert.equal(await role(), target);
    await tab.locator('tr').filter({ hasText: 'Beta' }).getByText(target === 'admin' ? '管理员' : '普通用户', { exact: true }).waitFor();
    if (target === 'admin') {
      const [assistant] = await request('/bots', undefined, bob);
      await request('/conversations', { bot_id: assistant.id, title: '仅 Beta 可见' }, bob);
      promoted = await page('/admin/', false, false, bob);
      assert.equal(await usage(promoted, bob), 1);
      await visible(promoted.locator('main'), '新建对话');
      assert.equal(await promoted.getByText('设为管理员', { exact: true }).count(), 0);
    }
  }
  await promoted.reload();
  await visible(promoted, '使用管理员账号进入管理后台');
  await promoted.getByRole('link', { name: '进入用户端' }).click();
  await promoted.getByRole('heading', { name: '开始一项工作' }).waitFor();
  await promoted.close();
  assert.deepEqual(writes, [{ role: 'admin' }, { role: 'user' }]);
  await tab.close();
  const overview = await page('/admin/', false, false, owner);
  assert.equal(await usage(overview, owner), 0);
  await overview.getByText(/实例运行时间/).waitFor();
  await visible(overview, '改为普通用户');
  await visible(overview, '设为管理员');
  await capture(ctx, overview, 'ui-overview');
  await overview.getByRole('link', { name: '查看审计日志' }).click();
  const filter = overview.getByLabel('精确筛选操作标识');
  await filter.fill('user.updated');
  await visible(overview, '最近 2 条记录');
  const demotion = overview.locator('tbody tr').filter({ hasText: '改为普通用户' });
  await visible(demotion, 'user.updated');
  const detail = demotion.getByRole('button');
  await detail.click();
  assert.equal(await detail.getAttribute('aria-expanded'), 'true');
  const evidence = overview.locator('tbody tr[id^="audit-"]');
  await visible(evidence, bob.user_id);
  assert.equal(JSON.parse(await evidence.locator('pre').innerText()).role, 'user');
  await capture(ctx, overview, 'ui-audit', 'table');
  await detail.click();
  assert.equal(await detail.getAttribute('aria-expanded'), 'false');
  await filter.fill('user.unknown');
  await visible(overview, '没有匹配的操作');
  await button(overview, '清除筛选').click();
  await visible(overview, '创建用户');
  assert.equal(await filter.inputValue(), '');
  await overview.close();
}

async function navigation(ctx, mobile) {
  const { request, page, alice } = ctx;
  const title = mobile ? '采购清单 · 手机' : '采购清单 · 桌面';
  const start = await ctx.conversation(title);
  const other = (await request('/bots')).find(bot => bot.name === '审查');
  const review = await request('/conversations', { title, bot_id: other.id });
  const tab = await page(start, mobile, true, alice, mobile ? short : undefined);
  const side = tab.locator(mobile ? '.ws-drawer' : '.ws-sidebar');
  const visit = async locator => mobile ? locator.tap() : locator.click();
  const open = async () => {
    if (mobile) await visit(button(tab, '打开菜单'));
    await side.waitFor();
  };
  const close = async () => {
    if (mobile) await side.waitFor({ state: 'hidden' });
  };
  const message = field(tab, '消息内容');
  const heading = tab.locator('header h1');
  const assistant = button(tab, '查看助手详情');
  const newChat = tab.getByRole('link', { name: '新对话', exact: true });
  const draft = '只属于开发的未发送草稿';
  await visible(tab.locator('header'), title);
  assert.equal(await assistant.count(), 1);
  await visible(assistant, '开发');
  if (mobile) await checkTargets(assistant, newChat, button(tab, '打开菜单'), button(tab, '添加与工具'), tab.getByLabel('对话选项'));
  await visit(tab.getByLabel('对话选项'));
  const menu = tab.locator('details.ws-chat-menu');
  await visible(menu, '删除对话');
  await tab.keyboard.press('Escape');
  assert.ok(await menu.evaluate(el => !el.open && el.querySelector('summary') === document.activeElement));
  await visit(tab.getByLabel('对话选项'));
  await visit(message);
  assert.ok(await menu.evaluate(el => !el.open));
  await message.fill(draft);
  await tab.keyboard.press('Control+k');
  const quick = field(side, '搜索工作空间');
  await quick.waitFor();
  if (mobile) await checkTargets(quick);
  await until(() => quick.evaluate(el => el === document.activeElement), 'focus search');
  await quick.press('Escape');
  await quick.waitFor({ state: 'hidden' });
  assert.ok(await button(side, '搜索工作空间').evaluate(el => el === document.activeElement));
  const nav = side.getByRole('navigation', { name: '常用功能' });
  assert.deepEqual(await nav.getByRole('link').evaluateAll(items => items.map(el => el.getAttribute('href'))), ['/executions', '/files', '/jobs']);
  const switchTo = side.getByRole('navigation', { name: '助手列表' }).getByRole('button').filter({ hasText: '审查' });
  assert.match((await switchTo.getAttribute('title')) ?? '', /继续/);
  await visit(switchTo);
  await tab.waitForURL('**/conversations/' + review.id);
  await close();
  await visible(assistant, '审查');
  await heading.filter({ hasText: title }).waitFor();
  assert.equal(await heading.innerText(), title);
  assert.equal(await assistant.locator('.ws-avatar').count(), 1);
  assert.equal(await message.inputValue(), '');
  assert.equal(await newChat.count(), 1);
  if (!mobile) await capture(ctx, tab, 'ui-switch');
  await visit(newChat);
  await tab.waitForURL('**/?bot=' + other.id);
  assert.equal(await field(tab, '任务内容').inputValue(), '');
  await visible(assistant, '审查');
  await open();
  await visit(side.getByRole('navigation', { name: '助手列表' }).getByRole('button').filter({ hasText: '开发' }));
  await tab.waitForURL('**' + start);
  await close();
  await visible(assistant, '开发');
  assert.equal(await message.inputValue(), draft);
  assert.equal(await assistant.locator('.ws-avatar').count(), 1);
  if (mobile) await capture(ctx, tab, 'ui-draft');
  await tab.close();
}

async function lists(ctx) {
  const { restart, page, alice, dev } = ctx;
  await restart(true, { executions: false });
  const editors = [await ctx.request('/bots', { name: '校对' }), await ctx.request('/bots', { name: '校对' })];
  const tab = await page('/notifications', true, false, alice, short);
  const writes = [];
  tab.on('request', req => {
    const path = new URL(req.url()).pathname;
    if (!path.startsWith('/v1/notifications') || req.method() === 'GET') return;
    if (path === '/v1/notifications/activity' && !req.postDataJSON()?.seen?.length) return;
    writes.push(path);
  });
  const selector = tab.getByLabel('按助手筛选通知');
  for (const editor of editors) {
    const option = selector.locator('option[value="' + editor.id + '"]');
    await option.waitFor({ state: 'attached' });
    assert.equal(await option.textContent(), '校对 · ' + editor.id.slice(-6));
  }
  await selector.selectOption(dev.id);
  await tab.getByLabel('只看未读').check();
  await visible(tab, '全账号 0 条未读');
  assert.ok(await button(tab, '全账号标为已读').isDisabled());
  assert.equal(await tab.getByRole('heading', { name: '通知', exact: true }).count(), 1);
  await button(tab, '打开菜单').tap();
  const nav = tab.getByRole('navigation', { name: '常用功能' });
  assert.deepEqual(await nav.getByRole('link').evaluateAll(items => items.map(el => el.getAttribute('href'))), ['/approvals', '/files', '/jobs']);
  await nav.getByRole('link', { name: '待办与动态' }).tap();
  const main = tab.locator('main');
  await main.getByRole('heading', { name: '提问与审批' }).waitFor();
  await button(main, '全部').tap();
  await tab.waitForURL('**/approvals?status=all');
  await tab.reload();
  assert.equal(await button(main, '全部').getAttribute('aria-pressed'), 'true');
  await tab.goBack();
  await selector.locator('option[value="' + dev.id + '"]').waitFor({ state: 'attached' });
  assert.equal(await selector.inputValue(), dev.id);
  assert.ok(await tab.getByLabel('只看未读').isChecked());
  assert.deepEqual(writes, []);
  await tab.goto(new URL('/conversations', tab.url()).href);
  const query = field(tab, '搜索标题或最近消息');
  await query.pressSequentially('context123456');
  assert.equal(await query.inputValue(), 'context123456');
  await tab.getByLabel('含已归档').check();
  await tab.getByLabel('按助手筛选对话').selectOption(dev.id);
  await tab.waitForURL(url => url.searchParams.get('assistant') === dev.id);
  await tab.reload();
  assert.equal(await query.inputValue(), 'context123456');
  assert.ok(await tab.getByLabel('含已归档').isChecked());
  await tab.goto(new URL('/bots', tab.url()).href);
  const editor = editors[1];
  const label = '校对 · ' + editor.id.slice(-6);
  const card = main.getByRole('article').filter({ hasText: label });
  await checkTargets(card.getByRole('link', { name: '开始对话' }), button(card, '编辑 ' + label));
  await button(card, '归档 ' + label).tap();
  await visible(tab.getByRole('dialog'), label);
  await button(tab.getByRole('dialog'), '取消').tap();
  await card.getByRole('link', { name: '开始对话' }).tap();
  await tab.waitForURL(url => url.searchParams.get('bot') === editor.id);
  await visible(button(tab, '查看助手详情'), label);
  await button(tab, '打开菜单').tap();
  await visible(tab.getByRole('navigation', { name: '助手列表' }), label);
  await button(tab, '搜索工作空间').tap();
  await field(tab, '搜索工作空间').fill('校对');
  for (const b of editors) await visible(tab.locator('.ws-drawer .ws-lookup'), '校对 · ' + b.id.slice(-6));
  assert.equal((await ctx.request('/bots')).filter(b => b.name === '校对').length, 2);
  await tab.close();
}

await fixture(async ctx => {
  await preferences(ctx);
  await password(ctx);
  await roles(ctx);
  console.log('偏好范围、审批策略、修改密码、角色确认、审计详情与用量分区通过');
  await navigation(ctx, false);
  await navigation(ctx, true);
  await lists(ctx);
  console.log('桌面与触屏同名助手和同名对话切换、草稿恢复、键盘焦点、导航范围和筛选恢复通过');
}, true, { releaseAll() {}, async onRequest() { return false; } });
