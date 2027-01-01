import assert from 'node:assert/strict';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { randomUUID } from 'node:crypto';
import { button, capture, field, fixture, gate, until, visible } from './upgrade-fixture.mjs';

const short = { width: 320, height: 620 };
const desktop = { width: 1366, height: 768 };

async function confirmLogout(tab, trigger, loginPath) {
  const dialog = tab.getByRole('dialog', { name: '退出登录？', exact: true });
  const cancel = button(dialog, '取消');
  const state = () => tab.evaluate(() => ({
    url: location.href,
    signedIn: Boolean(localStorage.getItem('wency.console.token')),
    drafts: Object.keys(localStorage).filter(key => key.startsWith('wency.draft.v2:')).map(key => localStorage.getItem(key)),
  }));
  const before = await state();
  assert.ok(before.signedIn);
  if (loginPath === '/login') assert.ok(before.drafts.some(value => value.includes('未发送的草稿')));
  await trigger.click();
  await cancel.and(tab.locator(':focus')).waitFor();
  assert.deepEqual(await state(), before);
  assert.ok(await dialog.evaluate(el => {
    const rect = el.getBoundingClientRect();
    return rect.width <= 360 && rect.top >= 0 && rect.bottom <= innerHeight && el.scrollWidth <= el.clientWidth;
  }));
  await cancel.click();
  await trigger.and(tab.locator(':focus')).waitFor();
  assert.deepEqual(await state(), before);
  await trigger.press('Enter');
  await cancel.and(tab.locator(':focus')).waitFor();
  await tab.keyboard.press('Escape');
  await trigger.and(tab.locator(':focus')).waitFor();
  assert.deepEqual(await state(), before);
  await trigger.click();
  await button(dialog, '退出登录').click();
  await tab.waitForURL(url => url.pathname === loginPath);
  assert.deepEqual(await state(), { url: new URL(loginPath, before.url).href, signedIn: false, drafts: [] });
}

async function settingsNavigation(ctx) {
  const path = await ctx.conversation('季度计划');
  const deviceName = 'OpenFlow Desktop · macOS';
  const { code } = await ctx.request('/pair/codes', {});
  const device = await ctx.request('/pair', { code, device_name: deviceName, platform: 'web' });
  const tab = await ctx.page(path, false, true, device, desktop);
  const side = tab.locator('.ws-sidebar');
  const settings = side.getByRole('link', { name: '设置', exact: true });
  const nav = tab.getByRole('navigation', { name: '设置分类' });
  const link = name => nav.getByRole('link', { name, exact: true });
  const theme = tab.getByRole('group', { name: '外观主题' });
  const heading = async name => {
    await tab.getByRole('heading', { name, level: 1, exact: true }).waitFor();
    assert.equal(await tab.getByRole('heading', { level: 1 }).count(), 1);
    assert.equal(await nav.locator('[aria-current="page"]').innerText(), name);
    assert.ok(await tab.locator('main').evaluate(el => el.scrollWidth <= el.clientWidth));
  };
  const writes = [];
  tab.on('request', req => {
    if (req.method() === 'PUT' && req.url().endsWith('/v1/settings')) writes.push(req.postDataJSON().values);
  });
  await field(tab, '消息内容').fill('未发送的草稿');
  assert.equal(await side.locator('.ws-side-footer a, .ws-side-footer button, .ws-side-footer summary').count(), 1);
  assert.equal(await side.getByRole('link', { name: '历史对话' }).count(), 0);
  await tab.route('**/v1/settings', route => route.fulfill({ status: 503, json: { detail: '读取偏好失败' } }), { times: 1 });
  await settings.press('Enter');
  await heading('偏好设置');
  await visible(tab, '读取偏好失败');
  assert.deepEqual(await nav.getByRole('group', { name: '工作空间' }).getByRole('link').allTextContents(), ['偏好设置', '历史对话', '事件触发']);
  assert.deepEqual(await nav.getByRole('group', { name: '个人账号' }).getByRole('link').allTextContents(), ['账号与安全', '登录设备']);
  await button(theme, '深色').click();
  assert.equal(await tab.locator('html').getAttribute('data-theme'), 'dark');
  await button(tab.getByRole('alert'), '重试').click();
  const developer = tab.getByRole('switch', { name: '开发者选项' });
  await developer.waitFor();
  await tab.reload();
  await developer.waitFor();
  assert.equal(await button(theme, '深色').getAttribute('aria-pressed'), 'true');
  await capture(ctx, tab, 'ui-settings-dark');
  await button(theme, '深色').press('ArrowLeft');
  assert.equal(await tab.locator('html').getAttribute('data-theme'), 'light');
  await button(theme, '跟随系统').click();
  await tab.emulateMedia({ colorScheme: 'dark' });
  await tab.locator('html[data-theme="dark"]').waitFor();
  await tab.emulateMedia({ colorScheme: 'light' });
  await tab.locator('html[data-theme="light"]').waitFor();
  assert.ok(await button(tab, '保存偏好').isDisabled());
  await capture(ctx, tab, 'ui-settings-nav');
  assert.equal(await link('工作区快照').count(), 0);
  await developer.click();
  await link('工作区快照').waitFor();
  await link('服务与凭证').click();
  await heading('服务与凭证');
  await link('偏好设置').click();
  await developer.click();
  await link('服务与凭证').waitFor({ state: 'detached' });
  await link('工作区快照').waitFor({ state: 'detached' });
  await link('账号与安全').click();
  await heading('账号与安全');
  const avatar = button(tab, '更换头像');
  const face = tab.getByRole('radio', { name: '人物 3' });
  const presets = tab.getByRole('radiogroup', { name: '内置头像' });
  const lastFace = presets.getByRole('radio', { name: '人物 24', exact: true });
  const sidebarFace = side.locator('.ws-side-footer .ui-avatar-user svg');
  await avatar.click();
  await face.check();
  await tab.keyboard.press('Escape');
  await until(() => avatar.evaluate(el => el === document.activeElement), 'avatar focus');
  assert.deepEqual(writes, []);
  await avatar.press('Enter');
  await lastFace.waitFor();
  const portraits = await presets.locator('.ui-avatar-user svg').evaluateAll(icons => icons.map(icon => icon.outerHTML));
  assert.equal(portraits.length, 24);
  assert.equal(new Set(portraits).size, portraits.length);
  const matchesLastFace = locator => locator.evaluate((icon, markup) => {
    const template = document.createElement('template');
    template.innerHTML = markup;
    return icon.isEqualNode(template.content.firstElementChild);
  }, portraits.at(-1));
  await presets.getByRole('radio', { name: '人物 23' }).check();
  await tab.keyboard.press('ArrowRight');
  assert.ok(await lastFace.isChecked());
  assert.ok(await matchesLastFace(tab.locator('.account-avatar-preview svg')));
  await until(() => tab.getByRole('dialog').evaluate(el => getComputedStyle(el).transform === 'none'), 'avatar dialog entrance');
  await capture(ctx, tab, 'account-avatar-picker', '.account-avatar-editor');
  await tab.route('**/v1/settings', route => route.fulfill({ status: 503, json: { detail: '头像保存失败' } }), { times: 1 });
  await button(tab, '保存头像').click();
  await visible(tab, '头像保存失败');
  assert.ok(await lastFace.isChecked());
  assert.equal((await ctx.request('/me')).user.avatar, '');
  await button(tab, '保存头像').click();
  await visible(tab, '头像已更新');
  assert.deepEqual(writes, [{ user_avatar: 'face:24' }, { user_avatar: 'face:24' }]);
  assert.ok(await matchesLastFace(sidebarFace));
  assert.equal((await ctx.request('/me', undefined, await ctx.otherDevice())).user.avatar, 'face:24');
  await tab.reload();
  await heading('账号与安全');
  assert.ok(await matchesLastFace(sidebarFace));
  await avatar.click();
  await until(() => lastFace.evaluate(el => el.checked && document.activeElement === el), 'saved avatar focus');
  await button(tab, '保存头像').click();
  await presets.waitFor({ state: 'hidden' });
  assert.equal(writes.length, 2);
  await link('登录设备').press('Enter');
  await heading('登录设备');
  await visible(tab, '当前设备');
  const current = tab.getByRole('row').filter({ hasText: '当前设备' });
  await capture(ctx, tab, 'ui-login-devices', '.ws-settings-panel .overflow-x-auto');
  for (const text of [deviceName, 'web']) {
    const singleLine = await current.getByText(text, { exact: true }).evaluate(el =>
      el.getBoundingClientRect().height <= Math.ceil(parseFloat(getComputedStyle(el).lineHeight)));
    assert.ok(singleLine, `登录设备中的 ${text} 应完整显示在一行`);
  }
  const revoke = button(current, '撤销');
  await revoke.click();
  await tab.getByRole('dialog', { name: '撤销设备？' }).waitFor();
  await tab.keyboard.press('Escape');
  await until(() => revoke.evaluate(el => el === document.activeElement), 'revoke focus');
  await link('历史对话').click();
  await heading('历史对话');
  const query = field(tab, '搜索标题或最近消息');
  await query.fill('季度');
  await query.dispatchEvent('keydown', { key: 'Enter', isComposing: true });
  await tab.waitForURL(url => url.searchParams.get('q') === '季度');
  await tab.reload();
  assert.equal(await query.inputValue(), '季度');
  await tab.locator('.ws-conversation-list').getByRole('link', { name: /季度计划/ }).click();
  await tab.waitForURL('**' + path);
  assert.equal(await field(tab, '消息内容').inputValue(), '未发送的草稿');
  await settings.click();
  await confirmLogout(tab, button(nav, '退出登录'), '/login');
  await tab.close();
  console.log('设置分类、加载重试、主题、开发者选项、头像、设备、历史对话、草稿与退出登录通过');
}

async function checkTargets(...locators) {
  for (const locator of locators) {
    await locator.waitFor();
    const [width, height, name] = await locator.evaluate(el => [el.offsetWidth, el.offsetHeight, el.getAttribute('aria-label') || el.innerText]);
    assert.ok(width >= 44 && height >= 44, `${name} 的点击区域为 ${width} × ${height}`);
  }
}

async function executionLimits(ctx, viewport, before, after) {
  const mobile = viewport.width < 640;
  const tab = await ctx.page('/settings', mobile, false, ctx.alice, viewport);
  const steps = tab.getByLabel('最大执行步数', { exact: true });
  const save = button(tab, '保存偏好');
  const activate = control => mobile ? control.tap() : control.press('Enter');
  assert.equal(await steps.inputValue(), String(before));
  assert.equal(await tab.getByText(/单轮 token 上限|上下文 token 预算/).count(), 0);
  assert.equal(await tab.getByLabel('每日 token 预算', { exact: true }).inputValue(), '0');
  const writes = [];
  tab.on('request', req => {
    if (req.method() === 'PUT' && req.url().endsWith('/v1/settings')) writes.push(req.postDataJSON().values);
  });
  if (mobile) await steps.tap();
  else await steps.focus();
  await steps.fill('1001');
  await activate(save);
  await until(() => steps.evaluate(el => el === document.activeElement && el.validity.rangeOverflow), 'step validation');
  assert.equal(writes.length, 0);
  await steps.fill(String(after));
  await activate(save);
  await visible(tab, '最大执行步数已保存');
  assert.deepEqual(writes, [{ max_steps: after }]);
  await tab.reload();
  assert.equal(await steps.inputValue(), String(after));
  await steps.evaluate(el => el.scrollIntoView({ block: 'center' }));
  await capture(ctx, tab, 'ui-steps-' + viewport.width + '-' + viewport.height);
  const settings = await ctx.request('/settings');
  assert.equal(settings.max_steps, after);
  assert.ok(!('max_turn_tokens' in settings));
  assert.equal((await ctx.request('/settings', undefined, ctx.bob)).max_steps, 200);
  await tab.close();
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

async function developerOptions(ctx, viewport) {
  const mobile = viewport.width < 640;
  const tab = await ctx.page('/settings', mobile, false, ctx.alice, viewport);
  const activate = control => mobile ? control.tap() : control.press('Enter');
  const toggle = tab.getByRole('switch', { name: '开发者选项' });
  const hooks = tab.getByRole('link', { name: '自动化钩子' });
  const heading = tab.getByRole('heading', { name: '自动化钩子', level: 1 });
  const prompt = tab.getByLabel('系统提示词');
  await toggle.waitFor();
  const memory = tab.getByRole('switch', { name: '自动记忆' });
  const scheduler = tab.getByRole('switch', { name: '暂停调度器' });
  await checkTargets(memory, scheduler, toggle);
  const policy = await tab.getByLabel('审批模式').elementHandle();
  for (const control of [memory, scheduler, toggle]) {
    const name = await control.getAttribute('aria-label');
    const label = await tab.getByText(name, { exact: true }).elementHandle();
    const [box, text, select] = await control.evaluate((el, elements) =>
      [el, ...elements].map(node => node.getBoundingClientRect().toJSON()), [label, policy]);
    if (mobile) {
      assert.ok(Math.abs(box.right - select.right) <= 1, name + ' 与选择框右侧对齐');
    } else {
      const gap = box.x - text.right;
      assert.ok(gap >= 8 && gap <= 24, name + ' 应紧邻开关');
      if (control !== toggle) {
        assert.ok(Math.abs(box.y + box.height / 2 - select.y - select.height / 2) <= 1, name + ' 与审批模式同排');
      }
    }
  }
  assert.equal(await hooks.count(), 0);
  await activate(toggle);
  await checkTargets(toggle, hooks);
  assert.ok(await button(tab, '保存偏好').isDisabled());
  await prompt.fill('临时偏好草稿');
  await activate(hooks);
  await heading.waitFor();
  assert.equal(new URL(tab.url()).pathname, '/settings/hooks');
  assert.equal(await tab.getByRole('navigation', { name: '定时任务分类' }).count(), 0);
  assert.equal(await tab.locator('a[href="/jobs"][aria-current="page"]').count(), 0);
  await activate(tab.getByRole('link', { name: '开发者选项' }));
  await hooks.waitFor();
  await tab.waitForSelector('a[href="/settings/hooks"]:focus');
  assert.equal(await prompt.inputValue(), '临时偏好草稿');
  await tab.goto(new URL('/jobs', tab.url()).href);
  const automation = tab.getByRole('navigation', { name: '定时任务分类' });
  await automation.getByRole('link', { name: '执行记录', exact: true }).waitFor();
  assert.equal(await automation.getByRole('link', { name: '任务管理', exact: true }).getAttribute('aria-current'), 'page');
  assert.equal(await hooks.count(), 0);
  await tab.goto(new URL('/hooks', tab.url()).href);
  await heading.waitFor();
  await tab.waitForURL('**/settings/hooks');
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
  const tab = await page('/settings', false, false, user, desktop);
  assert.equal(await tab.getByLabel('审批模式').inputValue(), 'off');
  const writes = [];
  tab.on('request', req => {
    if (req.method() !== 'GET' && /\/v1\/(settings|auth\/password)$/.test(req.url())) writes.push(new URL(req.url()).pathname);
  });
  await tab.locator('main').getByRole('link', { name: '账号与安全' }).click();
  for (const [label, value] of [['当前密码', current], ['新密码', next], ['确认新密码', next]]) {
    await tab.getByLabel(label, { exact: true }).fill(value);
  }
  const response = tab.waitForResponse(r => r.url().endsWith('/v1/auth/password') && r.request().method() === 'POST', { timeout: 30000 });
  await button(tab, '更新密码').click();
  const result = await response;
  assert.equal(result.status(), 200);
  assert.equal((await result.json()).ok, true);
  console.log('Password update HTTP 200 in', Math.round(result.request().timing().responseEnd), 'ms');
  await visible(tab, '密码已更新');
  assert.deepEqual(writes, ['/v1/auth/password']);
  assert.deepEqual(await tab.locator('main input[type=password]').evaluateAll(inputs => inputs.map(i => i.value)), ['', '', '']);
  const fresh = await request('/auth/login', { username, password: next });
  const saved = await request('/settings', undefined, fresh);
  assert.equal(saved.system_prompt, '保持原样');
  assert.equal(saved.approval_enabled, true);
  assert.equal(saved.approval_mode, 'off');
  await tab.close();

  await request('/users/' + fresh.user_id, { role: 'admin' }, { ...owner, method: 'PATCH' });
  const admin = await page('/admin/account', false, false, fresh, desktop);
  await admin.waitForURL('**/admin/users');
  const self = admin.getByRole('row').filter({ hasText: '当前用户' });
  const change = button(self, '修改密码');
  await change.waitFor();
  assert.deepEqual((await self.getByRole('cell').allTextContents()).slice(3, 6), ['0', '$0.00', '0 B']);
  const dialog = admin.getByRole('dialog', { name: '修改 ' + username + ' 的密码' });
  const submitted = [];
  admin.on('request', req => {
    if (['POST', 'PATCH', 'PUT'].includes(req.method())) submitted.push(new URL(req.url()).pathname);
  });
  await change.click();
  const oldPassword = dialog.getByLabel('当前密码', { exact: true });
  await oldPassword.and(admin.locator(':focus')).waitFor();
  await admin.keyboard.press('Escape');
  await change.and(admin.locator(':focus')).waitFor();
  await change.press('Enter');
  await oldPassword.fill(next);
  const updated = randomUUID();
  await dialog.getByLabel('新密码', { exact: true }).fill(updated);
  const confirm = dialog.getByLabel('确认新密码', { exact: true });
  await confirm.fill('different-password');
  await button(dialog, '更新密码').click();
  await visible(dialog, '请再次输入相同的密码');
  await confirm.and(admin.locator(':focus')).waitFor();
  assert.deepEqual(submitted, []);
  await confirm.fill(updated);
  const savedPassword = admin.waitForResponse(r => r.url().endsWith('/v1/auth/password'), { timeout: 30000 });
  await confirm.press('Enter');
  assert.equal((await savedPassword).status(), 200);
  await change.and(admin.locator(':focus')).waitFor();
  assert.deepEqual(submitted, ['/v1/auth/password']);
  assert.equal((await request('/auth/login', { username, password: updated })).user_id, fresh.user_id);
  await admin.close();
}

async function roles(ctx) {
  const { request, page, owner, bob } = ctx;
  const tab = await page('/admin/users', false, false, owner, desktop);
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
  const selfRow = tab.locator('tbody tr').filter({ hasText: '当前用户' });
  await selfRow.waitFor();
  assert.equal(await selfRow.getByRole('button', { name: /更改.*角色/ }).count(), 0);
  await tab.route('**/v1/users/' + bob.user_id, route => route.fulfill({ status: 503, json: { detail: '暂时无法更改角色' } }), { times: 1 });
  await change.click();
  await button(dialog, '设为管理员').click();
  await visible(dialog, '暂时无法更改角色');
  await visible(dialog, '普通用户 → 管理员');
  assert.equal(await role(), 'user');
  assert.deepEqual(writes.splice(0), [{ role: 'admin' }]);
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
      promoted = await page('/admin/', false, false, bob, desktop);
      assert.equal((await request('/metrics', undefined, bob)).conversations, 1);
      await visible(promoted, '全站用量');
      await visible(promoted, '这段时间暂无 Token 用量');
      assert.equal(await promoted.getByText('新建对话', { exact: true }).count(), 0);
      assert.equal(await promoted.getByText('设为管理员', { exact: true }).count(), 0);
    }
  }
  await request('/admin/usage', undefined, { ...bob, status: 403 });
  const denied = promoted.waitForResponse(response => response.url().includes('/v1/admin/usage?days='));
  await button(promoted, '刷新').click();
  assert.equal((await denied).status(), 403);
  await visible(promoted, '使用管理员账号进入管理后台');
  assert.equal(await promoted.getByRole('slider').count(), 0);
  await promoted.reload();
  await visible(promoted, '使用管理员账号进入管理后台');
  assert.equal(await promoted.getByRole('link').count(), 0);
  await button(promoted, '切换账号').click();
  await promoted.waitForURL('**/admin/login');
  await promoted.getByRole('heading', { name: '登录管理后台' }).waitFor();
  assert.equal(await promoted.getByRole('link').count(), 0);
  await capture(ctx, promoted, 'admin-login');
  await promoted.close();
  assert.deepEqual(writes, [{ role: 'admin' }, { role: 'user' }]);
  await tab.close();
  const overview = await page('/admin/', false, false, owner, desktop);
  assert.equal((await request('/metrics', undefined, owner)).conversations, 0);
  await visible(overview, '全站用量');
  await visible(overview, '实例服务');
  assert.equal(await overview.getByText(/审计日志|当前账号最近活动/).count(), 0);
  const { entries } = await request('/audit?action=user.updated', undefined, owner);
  assert.deepEqual(entries.filter(entry => entry.target === bob.user_id).map(entry => entry.detail.role), ['user', 'admin']);
  await overview.close();
}

async function navigation(ctx, mobile) {
  const { request, page, alice } = ctx;
  const title = mobile ? '采购清单 · 手机' : '采购清单 · 桌面';
  const start = await ctx.conversation(title);
  const other = (await request('/bots')).find(bot => bot.name === '审查');
  const review = await request('/conversations', { title, bot_id: other.id });
  const tab = await page(start, mobile, true, alice, mobile ? short : { width: 1366, height: 768 });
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
  const bots = side.getByRole('navigation', { name: '助手列表' });
  const resume = bots.getByRole('button').filter({ hasText: '开发' });
  const newChat = bots.getByRole('link', { name: '与「开发」开始新对话', exact: true });
  const draft = '只属于开发的未发送草稿';
  await visible(heading, '开发');
  assert.equal(await tab.locator('.ws-topbar').innerText(), '开发');
  assert.equal(await tab.getByLabel('对话选项').count(), 0);
  assert.equal(await assistant.count(), 1);
  await visible(assistant, '开发');
  if (mobile) await checkTargets(assistant, button(tab, '打开菜单'), button(tab, '添加与工具'));
  await visit(message);
  await message.fill(draft);
  await tab.keyboard.press('Control+k');
  const quick = field(tab.getByRole('dialog', { name: '搜索工作空间' }), '搜索工作空间');
  await quick.waitFor();
  if (mobile) await checkTargets(quick);
  await until(() => quick.evaluate(el => el === document.activeElement), 'focus search');
  await quick.press('Escape');
  await quick.waitFor({ state: 'hidden' });
  await message.and(tab.locator(':focus')).waitFor();
  if (mobile) await open();
  const nav = side.getByRole('navigation', { name: '常用功能' });
  assert.deepEqual(await nav.getByRole('link').evaluateAll(items => items.map(el => el.getAttribute('href'))), ['/skills', '/mcp', '/jobs']);
  assert.equal(await tab.getByRole('link', { name: '新对话', exact: true }).count(), 0);
  assert.equal(await bots.getByRole('link').count(), await bots.getByRole('button').count());
  const switchTo = bots.getByRole('button').filter({ hasText: '审查' });
  assert.match((await switchTo.getAttribute('title')) ?? '', /继续/);
  await visit(switchTo);
  await tab.waitForURL('**/conversations/' + review.id);
  await close();
  await visible(assistant, '审查');
  assert.equal(await heading.innerText(), '审查');
  assert.equal(await assistant.locator('.ws-avatar').count(), 1);
  assert.equal(await message.inputValue(), '');
  await open();
  const opacity = () => newChat.evaluate(el => getComputedStyle(el).opacity);
  if (mobile) {
    await checkTargets(resume, newChat);
    assert.equal(await opacity(), '1');
    await newChat.tap();
  } else {
    await heading.hover();
    assert.equal(await opacity(), '0');
    await resume.hover();
    assert.equal(await opacity(), '1');
    await capture(ctx, tab, 'ui-switch');
    await heading.hover();
    await resume.press('Tab');
    assert.ok(await newChat.evaluate(el => el === document.activeElement));
    assert.equal(await opacity(), '1');
    await newChat.press('Enter');
  }
  await tab.waitForURL('**/?bot=' + ctx.dev.id);
  await close();
  assert.equal(await field(tab, '任务内容').inputValue(), '');
  await visible(assistant, '开发');
  await open();
  await visit(resume);
  await tab.waitForURL('**' + start);
  await close();
  await visible(assistant, '开发');
  assert.equal(await message.inputValue(), draft);
  assert.equal(await assistant.locator('.ws-avatar').count(), 1);
  if (mobile) await capture(ctx, tab, 'ui-draft');
  await tab.close();
}

async function assistantList(ctx) {
  await ctx.request('/settings', { values: { model_provider: 'openai', model: 'review-chat' } }, { method: 'PUT' });
  const tab = await ctx.page('/settings', false, false, ctx.alice, desktop);
  await tab.route('**/v1/model-choices?bot_id=*', async route => {
    const response = await route.fetch();
    const menu = await response.json();
    for (const option of menu.options) {
      if (option.model === 'review-chat') option.name = '审阅模型';
    }
    await route.fulfill({ response, json: menu });
  });
  await tab.getByRole('link', { name: '管理助手', exact: true }).click();
  const list = tab.getByRole('list', { name: '助手列表' });
  const rows = list.getByRole('listitem');
  const review = rows.filter({ has: tab.getByRole('heading', { name: '审查', exact: true }) });
  const archived = tab.getByRole('checkbox', { name: '显示已归档' });
  await visible(review, '审阅模型');
  await visible(rows.filter({ hasText: '开发' }), 'queue-fixture');
  assert.doesNotMatch(await list.innerText(), /跟随账号偏好/);
  assert.ok(await rows.evaluateAll(items => items.length >= 2 && items.every((el, i) =>
    el.offsetWidth === el.parentElement.clientWidth && el.scrollWidth <= el.clientWidth &&
    (!i || el.offsetTop >= items[i - 1].offsetTop + items[i - 1].offsetHeight)
  )));
  const search = field(tab, '搜索助手');
  for (const term of ['审阅模型', 'review-chat']) {
    await search.fill(term);
    assert.equal(await rows.count(), 1);
    assert.ok(await review.isVisible());
  }
  await search.fill('审查');
  assert.equal(await rows.count(), 1);
  await button(review, '编辑 审查').press('Enter');
  await field(tab.getByRole('dialog'), '名称').waitFor();
  await tab.keyboard.press('Escape');
  await until(() => button(review, '编辑 审查').evaluate(el => document.activeElement === el), '助手编辑焦点恢复');
  assert.equal(await search.inputValue(), '审查');
  await button(review, '归档 审查').click();
  await button(tab.getByRole('dialog'), '归档').click();
  await archived.waitFor();
  assert.equal(await review.count(), 0);
  await tab.reload();
  await archived.check();
  await visible(review, '已归档');
  assert.equal(await review.getByRole('link').count(), 0);
  await button(review, '恢复 审查').click();
  await review.getByRole('link', { name: '与「审查」开始对话' }).click();
  const chip = button(tab, '选择模型');
  const menu = tab.getByRole('region', { name: '选择模型' });
  const details = tab.getByRole('complementary', { name: '助手详情' });
  await visible(chip, '审阅模型');
  await button(tab, '查看助手详情').click();
  await visible(details, '审阅模型');
  assert.equal(await details.getByText('审阅模型').getAttribute('title'), '审阅模型 · openai / review-chat');
  assert.doesNotMatch(await details.innerText(), /跟随账号偏好/);
  for (const [choice, expected] of [['queue-fixture openai', 'queue-fixture'], ['默认', '审阅模型']]) {
    await chip.click();
    await button(menu, choice).click();
    await visible(chip, expected);
    await visible(details, expected);
  }
  await tab.getByRole('link', { name: '管理助手', exact: true }).click();
  await visible(review, '审阅模型');
  await ctx.request('/settings', { values: { model: 'review-next' } }, { method: 'PUT' });
  await tab.reload();
  await visible(review, 'review-next');
  await visible(rows.filter({ hasText: '开发' }), 'queue-fixture');
  assert.equal(await archived.count(), 0);
  await tab.close();
  console.log('助手列表布局、模型名称与 ID 搜索、偏好更新、详情模型切换与恢复默认、编辑取消、归档和刷新恢复通过');
}

async function lists(ctx) {
  const { restart, page, alice, dev } = ctx;
  await restart(true, { executions: false });
  const editors = [await ctx.request('/bots', { name: '校对' }), await ctx.request('/bots', { name: '校对' })];
  const tab = await page('/settings', true, false, alice, short);
  const main = tab.locator('main');
  await tab.getByRole('switch', { name: '任务通知' }).waitFor();
  await button(tab, '打开菜单').tap();
  const nav = tab.getByRole('navigation', { name: '常用功能' });
  assert.deepEqual(await nav.getByRole('link').evaluateAll(items => items.map(el => el.getAttribute('href'))), ['/skills', '/mcp', '/jobs']);
  await tab.getByRole('link', {name: '设置', exact: true}).tap();
  await main.getByRole('link', {name: '历史对话', exact: true}).tap();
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
  const row = main.getByRole('listitem').filter({ hasText: label });
  await checkTargets(row.getByRole('link', { name: '开始对话' }), button(row, '编辑 ' + label));
  await button(row, '归档 ' + label).tap();
  await visible(tab.getByRole('dialog'), label);
  await button(tab.getByRole('dialog'), '取消').tap();
  await row.getByRole('link', { name: '开始对话' }).tap();
  await tab.waitForURL(url => url.searchParams.get('bot') === editor.id);
  await visible(button(tab, '查看助手详情'), label);
  await button(tab, '打开菜单').tap();
  const bots = tab.getByRole('navigation', { name: '助手列表' });
  await visible(bots, label);
  for (const bot of editors) {
    const link = bots.getByRole('link', { name: `与「校对 · ${bot.id.slice(-6)}」开始新对话`, exact: true });
    assert.equal(await link.getAttribute('href'), '/?bot=' + bot.id);
  }
  await button(tab, '搜索工作空间').tap();
  await field(tab, '搜索工作空间').fill('校对');
  for (const b of editors) await visible(tab.getByRole('listbox', { name: '搜索结果' }), '校对 · ' + b.id.slice(-6));
  assert.equal((await ctx.request('/bots')).filter(b => b.name === '校对').length, 2);
  await tab.close();
}

function seedUsage(ctx) {
  const db = new DatabaseSync(join(ctx.root, 'data', 'db', 'agent.db'));
  try {
    db.exec('PRAGMA busy_timeout=5000; BEGIN IMMEDIATE');
    const charge = db.prepare("INSERT INTO model_charges(id,user_id,day,amount_micros,settled) VALUES(?,?,?,?,1)");
    const record = db.prepare(`INSERT INTO inference_requests(user_id,request_id,device_id,request_hash,charge_id,
      model_id,provider,model,status,settlement,price_input,price_output,amount_micros,token_hold,input_tokens,output_tokens,created_at)
      VALUES(?,?,'fixture','fixture',?,'test','fixture','test','completed','settled',1,1,?,0,?,?,?)`);
    const now = Date.now();
    const series = [12500, 18300, 7400, 15600, 21900, 9200, 13200, 8600, 4500, 16200, 9000, 14300];
    for (const [index, volume] of series.entries()) {
      const day = new Date(now - index * 86400000).toISOString().slice(0, 10);
      for (const [user, share] of [[ctx.alice, 5], [ctx.bob, 3], [ctx.owner, 2]]) {
        for (let n = 0; n <= index % 3; n++) {
          const id = randomUUID();
          const tokens = volume * share;
          charge.run(id, user.user_id, day, tokens * 2);
          record.run(user.user_id, id, id, tokens * 2, tokens, tokens / 2, day + 'T00:00:00.000Z');
        }
      }
    }
    const historical = randomUUID();
    const priorDay = new Date(now - 40 * 86400000).toISOString().slice(0, 10);
    charge.run(historical, ctx.bob.user_id, priorDay, 1_250_000_000);
    record.run(ctx.bob.user_id, historical, historical, 1_250_000_000, 1_000_000_000, 250_000_000, priorDay + 'T00:00:00.000Z');
    db.exec('COMMIT');
  } finally {
    db.close();
  }
}

async function usageCharts(ctx, tab, gateway) {
  const slider = tab.getByRole('slider');
  const period = tab.getByRole('group', { name: '统计周期' });
  const metrics = tab.getByRole('group', { name: '趋势指标' });
  const data = await ctx.request('/admin/usage', undefined, ctx.owner);
  assert.equal(data.daily.length, 7);
  assert.equal(data.top_users[0].name, 'Alpha');
  const tokens = data.daily.reduce((sum, day) => sum + day.tokens, 0);
  await button(metrics, 'Token 用量 ' + tokens.toLocaleString('zh-CN')).waitFor();
  assert.equal(await metrics.getByRole('button').count(), gateway ? 4 : 5);
  assert.equal(await tab.getByRole('listitem').first().getByText('Alpha', { exact: true }).count(), 1);
  assert.equal(await button(period, '全部').count(), gateway ? 1 : 0);
  await capture(ctx, tab, 'admin-overview-' + mode, 'main');
  assert.ok(await tab.evaluate(() => document.documentElement.scrollHeight <= innerHeight));
  await slider.press('Home');
  assert.equal(await slider.getAttribute('aria-valuenow'), '1');
  await slider.press('ArrowRight');
  assert.equal(await slider.getAttribute('aria-valuetext'), data.daily[1].date + '，Token 用量 ' + data.daily[1].tokens.toLocaleString('zh-CN'));
  await metrics.getByRole('button', { name: /^推理请求/ }).click();
  await visible(tab, '推理请求趋势');
  await tab.route('**/v1/admin/usage?days=30', route => route.fulfill({ status: 503, json: { detail: '用量暂时无法加载' } }), { times: 1 });
  await button(period, '近 30 天').click();
  await visible(tab, '用量暂时无法加载');
  assert.equal(await slider.count(), 0);
  await button(tab, '重试').click();
  await slider.waitFor();
  assert.equal(await slider.getAttribute('aria-valuemax'), '30');
  await slider.hover({ position: { x: 1, y: 2 } });
  await tab.locator('[role="slider"][aria-valuenow="1"]').waitFor();
  assert.match(await slider.getAttribute('aria-valuetext'), /推理请求 0$/);
  await metrics.getByRole('button', { name: /^活跃用户/ }).click();
  await visible(tab, '活跃用户趋势');
  await metrics.getByRole('button', { name: /费用/ }).click();
  await visible(tab, gateway ? '已结算费用趋势' : '估算费用趋势');
  await capture(ctx, tab, 'admin-period-' + mode, 'main');
  const refreshed = tab.waitForResponse(r => r.url().endsWith('/v1/admin/usage?days=30'));
  await button(tab, '刷新').click();
  assert.ok((await refreshed).ok());
  assert.equal(await button(period, '近 30 天').getAttribute('aria-pressed'), 'true');
  if (!gateway) return;
  const summary = await ctx.request('/gateway/summary', undefined, ctx.owner);
  await button(period, '全部').click();
  await metrics.getByRole('button', { name: /^Token 用量/ }).click();
  const total = button(metrics, 'Token 用量 ' + summary.tokens.toLocaleString('zh-CN'));
  await total.waitFor();
  assert.equal(await total.getAttribute('title'), '1,254,189,500');
  await visible(total, '1.25B');
  await button(metrics, '推理请求 ' + summary.requests).waitFor();
  await button(metrics, '活跃用户 3').waitFor();
  await button(metrics, '已结算费用 ' + (summary.amount_micros / 1e6).toLocaleString('en-US', {
    style: 'currency', currency: 'USD', maximumFractionDigits: 6,
  })).waitFor();
  await visible(tab.getByRole('listitem').first(), 'Beta');
  assert.equal(await slider.getAttribute('aria-valuemax'), '41');
  await slider.press('Home');
  assert.match(await slider.getAttribute('aria-valuetext'), /Token 用量 1,250,000,000$/);
  await capture(ctx, tab, 'admin-all-gateway', 'main');
  await tab.route('**/v1/gateway/summary', route => route.fulfill({ status: 503, json: { detail: '网关状态暂时无法加载' } }), { times: 1 });
  await button(tab, '刷新').click();
  await visible(tab, '网关状态暂时无法加载');
  await button(tab, '重试').click();
  await visible(tab, '正在推理');
  assert.equal(await button(period, '全部').getAttribute('aria-pressed'), 'true');
  await total.waitFor();
  await button(period, '近 7 天').click();
  await button(metrics, 'Token 用量 ' + tokens.toLocaleString('zh-CN')).waitFor();
  await tab.route('**/v1/admin/usage?all=true', route => route.fulfill({ json: {
    daily: [{ date: '2027-01-01', tokens: 0, requests: 0, turns: 0, active_users: 0, cost_usd: 0 }],
    active_users: 0, top_users: [],
  } }), { times: 1 });
  await button(period, '全部').click();
  await visible(tab, '这段时间暂无 Token 用量');
  assert.equal(await slider.getAttribute('aria-valuemax'), '1');
  assert.ok(await slider.locator('path').evaluateAll(paths => paths.every(p => !/NaN|Infinity/.test(p.getAttribute('d')))));
}

async function individualQuota(ctx, tab, gateway) {
  const trigger = button(tab, '设置 Alpha 的配额');
  const dialog = tab.getByRole('dialog', { name: '设置 Alpha 的配额' });
  const limit = dialog.getByRole('spinbutton', { name: gateway ? '并发推理请求上限' : '并发对话轮次上限' });
  const size = dialog.getByRole('spinbutton', { name: '文件存储上限' });
  const unit = dialog.getByRole('combobox', { name: '单位' });
  const save = button(dialog, '保存配额');
  const path = '/users/' + ctx.alice.user_id;
  const read = () => ctx.request('/users', undefined, ctx.owner);
  const inherited = { concurrency: null, storage_bytes: null };
  await trigger.click();
  await limit.and(tab.locator(':focus')).waitFor();
  assert.equal(await limit.inputValue(), '');
  assert.equal(await size.inputValue(), '');
  assert.ok(await save.isDisabled());
  await tab.keyboard.press('Escape');
  await trigger.and(tab.locator(':focus')).waitFor();
  await trigger.press('Enter');
  await limit.fill('0');
  await save.click();
  assert.ok(await limit.evaluate(el => document.activeElement === el && el.validity.rangeUnderflow));
  await limit.fill('2');
  await size.fill('5');
  await unit.selectOption({ label: 'GB' });
  await capture(ctx, tab, 'admin-quota-' + mode, 'main,[role="dialog"]');
  await unit.selectOption({ label: 'KB' });
  await size.fill('1');
  await tab.route('**/v1' + path, route => route.fulfill({ status: 503, json: { detail: '暂时无法保存配额' } }), { times: 1 });
  await save.click();
  await visible(dialog, '暂时无法保存配额');
  assert.equal(await size.inputValue(), '1');
  assert.equal(await limit.inputValue(), '2');
  const submitted = tab.waitForResponse(r => r.url().endsWith('/v1' + path) && r.request().method() === 'PATCH');
  await size.press('Enter');
  const response = await submitted;
  assert.ok(response.ok());
  const quota = { concurrency: 2, storage_bytes: 1024 };
  assert.deepEqual(response.request().postDataJSON(), { quota });
  await dialog.waitFor({ state: 'hidden' });
  const { users } = await read();
  for (const user of users) assert.deepEqual(user.quota, user.id === ctx.alice.user_id ? quota : inherited);
  const usage = await ctx.request(path + '/resources', undefined, ctx.owner);
  assert.equal(usage.files_bytes, 1536);
  assert.equal(usage.files_limit, 1024);
  if (!gateway) {
    const form = new FormData();
    form.append('file', new Blob(['extra'], { type: 'text/plain' }), '新增文件.txt');
    await ctx.request('/files', form, { ...ctx.alice, status: 413 });
  }
  await tab.reload();
  await trigger.click();
  assert.equal(await limit.inputValue(), '2');
  assert.equal(await size.inputValue(), '1');
  assert.equal(await unit.inputValue(), '1024');
  await button(dialog, '恢复默认').click();
  assert.equal(await limit.inputValue(), '');
  assert.equal(await size.inputValue(), '');
  await save.click();
  await dialog.waitFor({ state: 'hidden' });
  assert.deepEqual((await read()).users.find(user => user.id === ctx.alice.user_id).quota, inherited);
  if (!gateway) {
    const file = await ctx.upload('恢复后上传.txt', 'extra');
    await ctx.request('/files/' + file.id, null, { method: 'DELETE' });
  }
}

async function adminModes(ctx) {
  seedUsage(ctx);
  await ctx.upload('用量样例.txt', 'a'.repeat(1536));
  await ctx.upload('用量副本.txt', 'a'.repeat(1536));
  await ctx.request('/config', { values: { BACKUP_KEEP: '12', OPENAI_API_KEY: randomUUID() } }, { ...ctx.owner, method: 'PUT' });
  for (const gateway of [false, true]) {
    mode = gateway ? 'gateway' : 'full';
    await ctx.restart();
    const tab = await ctx.page('/admin/', false, false, ctx.owner, desktop);
    await tab.emulateMedia({ reducedMotion: 'reduce', colorScheme: gateway ? 'dark' : 'light' });
    const requests = [];
    const writes = [];
    tab.on('request', req => {
      const path = new URL(req.url()).pathname;
      if (path.startsWith('/v1/')) requests.push(path);
      if (path === '/v1/config' && req.method() === 'PUT') writes.push(req.postDataJSON().values);
    });
    const nav = tab.getByRole('navigation', { name: '管理后台' });
    const sidebar = tab.locator('aside');
    const version = 'v' + ctx.owner.server_version;
    const check = async (name, title = name) => {
      await tab.getByRole('heading', { level: 1, name: title, exact: true }).waitFor();
      assert.equal(await tab.title(), 'OpenFlow');
      const brand = sidebar.getByText('OpenFlow', { exact: true });
      const logo = brand.locator('img');
      const label = brand.locator('..').getByText(version, { exact: true });
      await label.waitFor();
      assert.ok(await label.evaluate(el => el.scrollWidth <= el.clientWidth));
      assert.equal(await tab.locator('main').getByText(/^v\d+\.\d+/).count(), 0);
      const icon = await tab.locator('link[rel="icon"]').evaluate(link => link.href);
      assert.equal(await logo.evaluate(async img => {
        await img.decode();
        return img.currentSrc;
      }), icon);
      assert.equal(await tab.locator('h1:visible').count(), 1);
      assert.deepEqual(await nav.getByRole('link').allTextContents(), ['总览', '用户', '模型']);
      assert.deepEqual(await sidebar.getByRole('button').evaluateAll(buttons => buttons.map(b => b.getAttribute('aria-label'))),
        ['主题：跟随系统', '退出登录']);
      assert.equal(await tab.locator('a[href="/"], a[href="/login"]').count(), 0);
      assert.equal(await nav.locator('[aria-current="page"]').innerText(), name);
      assert.ok(await tab.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    };
    const services = tab.getByRole('status', { name: '服务状态' });
    const service = label => services.getByText(label, { exact: true }).locator('..');
    const overview = async () => {
      await check('总览', gateway ? '网关总览' : '总览');
      await visible(service('实例服务'), '正常');
      if (gateway) {
        const state = tab.getByRole('region', { name: '网关状态' });
        await visible(state, '正在推理');
        await visible(state, '待核对用量');
        await visible(state, '共享群聊');
        const cells = state.locator(':scope > div');
        assert.equal(await cells.count(), 4);
        assert.equal(await cells.evaluateAll(items => new Set(items.map(item => item.getBoundingClientRect().top)).size), 1);
        assert.equal(await tab.getByText(/累计推理|累计用量|累计已结算/).count(), 0);
      }
      assert.deepEqual(await services.locator(':scope > div').allTextContents(),
        gateway ? ['实例服务正常'] : ['实例服务正常', '数据库正常', '执行器正常']);
      assert.equal(await tab.getByText(/当前账号用量|实例运行时间|对话准备情况|浏览器服务|运行正常|服务降级/).count(), 0);
      assert.equal(await tab.locator('.ui-page-header').innerText(), gateway ? '网关总览' : '总览');
    };
    const home = await nav.getByRole('link', { name: '总览' }).evaluate(link => link.href);
    if (gateway) await tab.evaluate(() => localStorage.setItem('wency.admin.density', 'compact'));
    await tab.route('**/v1/health', route => route.fulfill({ status: 503, json: { detail: '实例状态暂时不可用' } }), { times: 1 });
    await tab.reload();
    await visible(tab, '实例状态暂时不可用');
    assert.equal(await sidebar.getByText(/^v\d+\.\d+/).count(), 0);
    await button(tab, '重试').click();
    await overview();
    await button(sidebar, '主题：跟随系统').click();
    await button(sidebar, '主题：深色').click();
    await button(sidebar, '主题：浅色').click();
    await tab.locator(gateway ? 'html[data-theme="dark"]' : 'html[data-theme="light"]').waitFor();
    for (const path of ['backups', 'plugins', 'audit', 'api-docs']) {
      await tab.goto(new URL('/admin/' + path + '?old=1', tab.url()).href);
      await tab.waitForURL(home);
      await overview();
    }
    await usageCharts(ctx, tab, gateway);
    const chart = await tab.getByRole('slider').boundingBox();
    const row = await services.boundingBox();
    assert.ok(row.y > chart.y + chart.height && row.y + row.height <= desktop.height);
    if (!gateway) {
      await tab.route('**/v1/health', async route => {
        const response = await route.fetch();
        await route.fulfill({ response, json: { ...await response.json(), version: '1.2.3-rc.1', status: 'degraded', executor: false, browser: false } });
      }, { times: 1 });
      await button(tab, '刷新').click();
      await visible(service('实例服务'), '降级');
      await visible(sidebar, 'v1.2.3-rc.1');
      await visible(service('执行器'), '离线');
      assert.equal(await tab.getByText(/浏览器服务/).count(), 0);
      assert.equal(await tab.locator('.ui-page-header').innerText(), '总览');
      assert.deepEqual(await services.locator(':scope > div').allTextContents(), ['实例服务降级', '数据库正常', '执行器离线']);
      await button(tab, '刷新').click();
      await overview();
    }
    assert.deepEqual(requests.filter(path => ['/v1/users', '/v1/metrics', '/v1/workspace/start', '/v1/models'].includes(path)), []);
    await ctx.request('/admin/usage', undefined, { ...ctx.alice, status: 403 });
    await nav.getByText('用户').click();
    await check('用户');
    const table = tab.getByRole('table');
    const alpha = table.getByRole('row').filter({ hasText: 'Alpha' });
    await visible(alpha, '1.5 KB');
    assert.deepEqual(await table.getByRole('columnheader').allTextContents(), [
      '用户', '角色', '状态', '累计 Token 用量', gateway ? '累计已结算费用' : '累计估算费用', '文件占用', '创建时间', '操作',
    ]);
    assert.deepEqual((await alpha.getByRole('cell').allTextContents()).slice(3, 6), ['2.09M', '$2.79', '1.5 KB']);
    for (const [name, short, exact] of [['Default', '837.9K', '837,900'], ['Alpha', '2.09M', '2,094,750'], ['Beta', '1.25B', '1,251,256,850']]) {
      const cell = table.getByRole('row').filter({ hasText: name }).getByRole('cell', { name: exact, exact: true });
      assert.equal(await cell.innerText(), short);
      assert.equal(await cell.getAttribute('title'), exact);
    }
    await visible(table.getByRole('row').filter({ hasText: 'Beta' }), '0 B');
    assert.equal(await tab.getByRole('button', { name: /资源/ }).count(), 0);
    assert.equal(await tab.getByRole('region', { name: '账号资源' }).count(), 0);
    assert.equal(requests.filter(path => path === '/v1/users').length, 1);
    await capture(ctx, tab, 'admin-users-' + mode, 'main,main .overflow-x-auto');
    const checkWidth = async () => {
      assert.deepEqual(await table.locator('th,td').evaluateAll(cells => cells
        .filter(cell => cell.scrollWidth > cell.clientWidth + 1).map(cell => cell.textContent)), []);
    };
    await checkWidth();
    assert.equal(await alpha.getByRole('cell').first().evaluate(cell => getComputedStyle(cell).paddingTop), '12px');
    assert.equal(await nav.getByRole('link').first().evaluate(link => getComputedStyle(link).paddingTop), '8px');
    await tab.route('**/v1/users', route => route.fulfill({ status: 503, json: { detail: '暂时无法加载用户列表' } }), { times: 1 });
    await button(tab, '刷新').click();
    await visible(tab, '暂时无法加载用户列表');
    await button(tab, '重试').click();
    await visible(alpha, '2.09M');
    assert.equal(requests.filter(path => path === '/v1/users').length, 3);
    assert.deepEqual(requests.filter(path => path.endsWith('/resources')), []);
    await button(tab, '新建用户').click();
    const name = tab.getByRole('dialog').getByLabel('名称', { exact: true });
    await name.focus();
    await capture(ctx, tab, 'admin-create-' + mode);
    const ime = await tab.context().newCDPSession(tab);
    await ime.send('Input.imeSetComposition', { text: '临时用户', selectionStart: 4, selectionEnd: 4 });
    await ime.send('Input.insertText', { text: '临时用户' });
    assert.equal(await name.inputValue(), '临时用户');
    await ime.detach();
    await tab.keyboard.press('Escape');
    await button(tab, '新建用户').and(tab.locator(':focus')).waitFor();
    await individualQuota(ctx, tab, gateway);
    for (const [action, title] of [['设置密码', '设置 Alpha 的密码'], ['禁用', '停用用户'], ['删除', '删除用户']]) {
      const trigger = button(alpha, action);
      await trigger.click();
      await tab.getByRole('dialog', { name: title }).waitFor();
      await tab.keyboard.press('Escape');
      await trigger.and(tab.locator(':focus')).waitFor();
    }
    await nav.getByText('模型').press('Enter');
    await check('模型');
    assert.equal(await tab.getByRole('group', { name: '模型分区' }).count(), 0);
    const clients = tab.getByRole('table', { name: '供应商列表', exact: true });
    const catalog = name => tab.getByRole('table', { name: name + ' 的模型列表', exact: true });
    const providerRow = name => clients.getByRole('row').filter({ has: button(tab, '查看 ' + name + ' 的模型') });
    await catalog('OpenAI 兼容').getByText('queue-fixture', { exact: true }).waitFor();
    await checkWidth();
    await tab.mouse.move(0, 0);
    await tab.getByText('Alpha 的配额已生效', { exact: true }).waitFor({ state: 'hidden' });
    await capture(ctx, tab, 'admin-models-' + mode, 'main,.table-shell');
    await providerRow('OpenAI Responses').getByRole('cell').nth(1).click();
    await catalog('OpenAI Responses').waitFor();
    assert.equal(await catalog('OpenAI 兼容').count(), 0);
    assert.equal(await button(clients, '查看 OpenAI Responses 的模型').getAttribute('aria-pressed'), 'true');
    await tab.reload();
    await catalog('OpenAI Responses').waitFor();
    await button(clients, '查看 OpenAI 兼容 的模型').press('Enter');
    await catalog('OpenAI 兼容').waitFor();
    const addProvider = button(tab, '添加供应商');
    await addProvider.click();
    const editor = tab.getByRole('dialog');
    await editor.getByLabel('名称', { exact: true }).and(tab.locator(':focus')).waitFor();
    await capture(ctx, tab, 'admin-providers-' + mode);
    const providerName = editor.getByLabel('名称', { exact: true });
    const input = await tab.context().newCDPSession(tab);
    await input.send('Input.imeSetComposition', { text: '临时服务', selectionStart: 4, selectionEnd: 4 });
    await input.send('Input.insertText', { text: '临时服务' });
    await input.detach();
    await button(editor, '添加').click();
    await editor.getByText(/名称需用字母或数字开头/).waitFor();
    assert.equal(await providerName.inputValue(), '临时服务');
    await tab.keyboard.press('Escape');
    await addProvider.and(tab.locator(':focus')).waitFor();
    await button(providerRow('OpenAI 兼容'), '配置 OpenAI 兼容').click();
    const key = editor.getByLabel('API Key', { exact: true });
    assert.equal(await key.inputValue(), '');
    await button(editor, '清除').click();
    assert.ok(await key.isDisabled());
    await button(editor, '撤销').click();
    assert.ok(await key.isEnabled());
    assert.ok(await button(editor, '保存').isDisabled());
    await button(editor, '高级配置').click();
    await button(editor, '收起高级').waitFor();
    await capture(ctx, tab, 'admin-config-' + mode);
    await button(editor, '取消').click();
    await button(tab, '模型路由').click();
    const sort = editor.getByRole('combobox', { name: '排序', exact: true });
    await sort.waitFor();
    await visible(editor, 'OpenRouter 路由偏好');
    await capture(ctx, tab, 'admin-routing-' + mode);
    assert.equal(await editor.getByText(/辅助模型|图像与视频/).count(), 0);
    assert.equal(await editor.getByLabel('回退 Provider').count(), gateway ? 0 : 1);
    const order = gateway ? 'price' : 'latency';
    const initial = await sort.inputValue();
    await sort.selectOption(order);
    await button(editor, '取消').click();
    assert.equal(writes.length, 0);
    await button(tab, '模型路由').click();
    assert.equal(await sort.inputValue(), initial);
    await sort.selectOption(order);
    await button(editor, '保存 (1)').click();
    await editor.waitFor({ state: 'hidden' });
    await tab.reload();
    await button(tab, '模型路由').click();
    assert.equal(await sort.inputValue(), order);
    assert.deepEqual(writes.splice(0), [{ PROVIDER_ROUTING_SORT: order }]);
    await button(editor, '取消').click();
    await tab.goto(new URL('/admin/config', tab.url()).href);
    await tab.waitForURL('**/admin/models');
    await addProvider.waitFor();
    await check('模型');
    await nav.getByText('用户').click();
    const userTabs = tab.getByRole('group', { name: '用户分区' });
    await button(userTabs, '请求限流').click();
    await visible(tab, 'API 请求限制');
    await check('用户');
    await capture(ctx, tab, 'admin-limits-' + mode);
    assert.equal(await tab.getByText(/定时备份|长期记忆后端|事件保留天数|工具与安全|服务与调度/).count(), 0);
    assert.equal(await tab.getByRole('switch', { name: '启用调度器' }).count(), 0);
    assert.equal(await tab.getByText(/用户配额|单用户存储配额|单用户并发/).count(), 0);
    await visible(tab, '每台设备的 API 请求');
    await visible(tab, '每个 IP 的设备配对与登录');
    await tab.getByText(/任意 10 分钟内最多尝试配对 5 次。登录和首次设置密码另计，合计最多 10 次/).waitFor();
    const pairing = tab.getByRole('spinbutton', { name: '配对次数限制', exact: true });
    await pairing.fill('0');
    await visible(tab, '设备配对、登录和首次设置密码的次数不限。');
    await pairing.fill('3');
    await tab.getByText(/最多尝试配对 3 次。登录和首次设置密码另计，合计最多 6 次/).waitFor();
    await tab.reload();
    const limit = tab.getByRole('spinbutton', { name: '请求统计时长（秒）', exact: true });
    await limit.fill('0');
    await button(tab, '保存 (1)').click();
    assert.ok(await limit.evaluate(el => document.activeElement === el && el.validity.rangeUnderflow));
    assert.equal(writes.length, 0);
    const value = gateway ? '3' : '2';
    await limit.fill(value);
    await tab.getByText(new RegExp('任意 ' + value + ' 秒内最多发送 240 次请求')).waitFor();
    await tab.route('**/v1/config', route => route.fulfill({ status: 503, json: { detail: '配置暂时无法保存' } }), { times: 1 });
    await button(tab, '保存 (1)').click();
    await visible(tab, '配置暂时无法保存');
    assert.equal(await limit.inputValue(), value);
    const saving = gate();
    await tab.route('**/v1/config', async route => {
      await saving.hold();
      await route.continue();
    }, { times: 1 });
    await button(tab, '保存 (1)').click();
    await saving.wait;
    try {
      await limit.fill('4');
    } finally {
      saving.release();
    }
    await visible(tab, '部分配置已保存，重启 API 后生效。');
    assert.equal(await limit.inputValue(), '4');
    assert.ok(await button(tab, '保存 (1)').isEnabled());
    assert.deepEqual(writes, Array(2).fill({ API_RATE_WINDOW_SECONDS: value }));
    await button(tab, '重启 API').click();
    await button(tab.getByRole('dialog'), '取消').click();
    await tab.reload();
    await button(userTabs, '请求限流').waitFor();
    assert.equal(await limit.inputValue(), value);
    assert.ok(await button(tab, '保存').isDisabled());
    const config = await ctx.request('/config', undefined, ctx.owner);
    const fields = config.sections.flatMap(section => section.groups.flatMap(group => group.fields));
    assert.equal(fields.find(field => field.key === 'BACKUP_KEEP').value, '12');
    assert.ok(fields.find(field => field.key === 'OPENAI_API_KEY').overridden);
    assert.deepEqual(requests.filter(path => /^\/v1\/(audit|backups|plugins|openapi\.json|config\/restart)/.test(path)), []);
    if (gateway) assert.deepEqual(requests.filter(path => /^\/v1\/(workspace|metrics|heartbeat)/.test(path)), []);
    await confirmLogout(tab, button(sidebar, '退出登录'), '/admin/login');
    await tab.close();
    await ctx.request('/config', { values: { API_RATE_WINDOW_SECONDS: null } }, { ...ctx.owner, method: 'PUT' });
    console.log(mode, '总览图表、用户累计用量和文件去重、列表刷新重试、个人配额读写与恢复、后台导航、旧链接、模型路由和用户限流失败重试通过');
  }
}

let mode = 'full';
await fixture(async ctx => {
  if (process.env.WENCY_TEST_BOTS_ONLY) return assistantList(ctx);
  if (process.env.WENCY_TEST_CHAT_ONLY) return navigation(ctx, false);
  if (process.env.WENCY_TEST_ADMIN_ONLY) {
    if (process.env.WENCY_TEST_ADMIN_ONLY !== 'navigation') {
      await password(ctx);
      await roles(ctx);
    }
    await adminModes(ctx);
    return;
  }
  await settingsNavigation(ctx);
  if (process.env.WENCY_TEST_SETTINGS_ONLY) {
    await developerOptions(ctx, { width: 1366, height: 768 });
    await executionLimits(ctx, { width: 1366, height: 768 }, 200, 150);
    return;
  }
  await executionLimits(ctx, { width: 1440, height: 1000 }, 200, 150);
  await executionLimits(ctx, { width: 390, height: 844 }, 150, 1000);
  await executionLimits(ctx, { width: 320, height: 395 }, 1000, 200);
  await preferences(ctx);
  await developerOptions(ctx, { width: 1440, height: 1000 });
  await developerOptions(ctx, short);
  await password(ctx);
  await roles(ctx);
  console.log('偏好范围、审批策略、修改密码、角色确认、权限与用量分区通过');
  await navigation(ctx, false);
  await navigation(ctx, true);
  await assistantList(ctx);
  await lists(ctx);
  console.log('桌面与触屏同名助手和同名对话切换、草稿恢复、键盘焦点、导航范围和筛选恢复通过');
  await adminModes(ctx);
}, true, { apiEnv: () => ({ WENCY_SERVER_MODE: mode }), releaseAll() {}, async onRequest() { return false; } });
