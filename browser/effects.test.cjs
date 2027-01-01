'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const { chromium } = require('playwright');
const { inspectEffect } = require('./effects');

test('classify the actual control, form and origin without submitting or exposing input', async t => {
  const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE || undefined });
  t.after(() => browser.close());
  const page = await browser.newPage();
  await page.route('**/*', route => route.fulfill({
    contentType: 'text/html; charset=utf-8',
    body: '<form action="/search"><input type="search" name="q"><button id="go">搜索</button></form>' +
      '<form action="/message" method="post"><input id="msg"><button id="ok">发送</button></form>' +
      '<input type="password" id="pw" value="sensitive"><textarea id="draft"></textarea>' +
      '<a href="/test.exe" id="binary">软件</a><input id="direct" onchange="alert(1)">' +
      '<a id="article" href="/post/123">已发送邮件</a><input id="hotpot">' +
      '<a href="/guide" id="nav">指南</a><a href="/download/report.pdf" download id="pdf">下载</a>' +
      '<a href="https://other.test/report.pdf" download id="other">下载</a>' +
      '<a href="/delete?id=2" id="link">详情</a><button type="button" id="opaque">下一步</button>' +
      '<button type="button" id="pay"><span>付款</span></button>',
  }));
  await page.goto('https://test.invalid/');
  const inspect = async (op, selector, body = {}) => {
    if (op === 'press') await page.focus(selector);
    const { effect, handle } = await inspectEffect(page, op, { selector, ...body }, 2500);
    await handle.dispose();
    assert.deepEqual(Object.keys(effect).sort(), ['kind', 'version']);
    assert.match(effect.version, /^[a-f0-9]{64}$/);
    return effect;
  };
  for (const [op, selector, body, expected] of [
    ['click', '#article', {}, 'navigate'],
    ['type', '#hotpot', {}, 'edit'],
    ['click', '#nav', {}, 'navigate'],
    ['click', '#binary', {}, 'external_download'],
    ['type', '#direct', {}, 'commit'],
    ['click', '#go', {}, 'search'],
    ['type', '[name=q]', { submit: true }, 'search'],
    ['press', '[name=q]', { key: 'Enter' }, 'search'],
    ['type', '#msg', { submit: false }, 'edit'],
    ['type', '#msg', { submit: true }, 'submit'],
    ['press', '#msg', { key: 'Enter' }, 'submit'],
    ['press', '#draft', { key: 'Backspace' }, 'edit'],
    ['type', '#pw', {}, 'credentials'],
    ['click', '#ok', {}, 'commit'],
    ['click', '#link', {}, 'commit'],
    ['click', '#pay span', {}, 'commit'],
    ['download', '#pay', {}, 'commit'],
    ['click', '#pdf', {}, 'download'],
    ['download', '#pdf', {}, 'download'],
    ['download', '#other', {}, 'external_download'],
    ['click', '#opaque', {}, 'unknown'],
  ]) assert.equal((await inspect(op, selector, body)).kind, expected, op + ' ' + selector);
  const original = await inspect('click', '#nav');
  assert.deepEqual(original, await inspect('click', '#nav'));
  await page.locator('#nav').evaluate(el => { el.href = '/other'; });
  assert.notEqual(original.version, (await inspect('click', '#nav')).version);
  assert.equal(page.url(), 'https://test.invalid/');
});
