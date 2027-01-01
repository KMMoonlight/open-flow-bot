import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { parseArgs } from 'node:util';
import { fixture, until } from './queue-fixture.mjs';

const button = (tab, name) => tab.getByRole('button', { name, exact: true });
const box = tab => tab.getByRole('textbox', { name: '消息内容' });
const send = text => ({ client_msg_id: randomUUID(), text });

async function baseline({ output, request, bob, hold, page, conversation, upload }) {
  const path = await conversation();
  const file = await upload('alpha.txt');
  const t1 = await hold(path, 'baseline');
  const pc = await page(path);
  const phone = await page(path, false);
  for (const tab of [pc, phone]) {
    await button(tab, '停止').waitFor();
    await box(tab).fill('再列出风险');
    assert.equal(await button(tab, '排到后面').count(), 0);
    await tab.screenshot({ path: join(output, tab === pc ? 's0-desktop.png' : 's0-mobile.png'), animations: 'disabled' });
  }
  await box(pc).press('Enter');
  assert.equal(await box(pc).inputValue(), '再列出风险');
  await request(path + '/turns', send('再列出风险'), { status: 409 });
  const retry = await request(path + '/turns', t1.body, { status: 202 });
  assert.equal(retry.id, t1.turn.id);
  await request(path, null, { token: bob.token, status: 404 });
  await request('/files/' + file.id, null, { token: bob.token, status: 404 });
  t1.release();
  await until(async () => (await request('/turns/' + retry.id)).status === 'completed', 'T1 completion');
  console.log('PASS S0: desktop + mobile stop only, 409 busy, 202 same request same turn, owner isolation');
}

const { values: options } = parseArgs({ options: {
  baseline: { type: 'boolean' }, 'api-only': { type: 'boolean' }, 'web-only': { type: 'boolean' }, rounds: { type: 'string', default: '1' },
} });
const rounds = Number(options.rounds);
assert.ok(Number.isSafeInteger(rounds) && rounds > 0);

async function acceptance(env) {
  const { request, conversation, controlled, hold, calls, upload, restart, root, bob } = env;
  const queue = path => path + '/queue';
  const waitQueue = (path, reason) => until(async () => {
    const snapshot = await request(queue(path));
    return snapshot.pause_reason === reason && snapshot;
  }, path + ' paused ' + reason);
  const resume = (path, snapshot) => request(queue(path) + '/resume', { revision: snapshot.revision });
  function turns(path) {
    const db = new DatabaseSync(join(root, 'data/db/agent.db'), { readOnly: true });
    try {
      return db.prepare(`SELECT t.status, t.id, t.client_msg_id, q.id AS item_id, m.content
        FROM turns t LEFT JOIN queue_items q ON q.turn_id=t.id
        LEFT JOIN messages m ON m.turn_id=t.id AND m.role='user'
        WHERE t.conversation_id=? ORDER BY t.rowid`).all(path.split('/').at(-1));
    } finally { db.close(); }
  }
  async function done(path, expected, itemCount = 1) {
    const rows = await until(() => {
      const t = turns(path);
      return t.length >= expected.length && t.at(-1).status === 'completed' && t;
    }, 'turns ' + expected.join(','));
    assert.deepEqual(rows.map(row => row.content.split('\n')[0]), expected);
    assert.equal(rows.filter(row => row.item_id).length, itemCount);
    assert.equal(new Set(rows.map(r=>r.id)).size, rows.length);
    const beginning = calls.indexOf(expected[0]);
    assert.notEqual(beginning, -1);
    assert.deepEqual(calls.slice(beginning), expected);
    const end = await request(queue(path));
    assert.deepEqual(end.items, []);
    assert.equal(end.pause_reason, null);
    return rows;
  }
  const enqueue = (path, text) => request(queue(path), send(text));
  if (options['web-only']) return browserAcceptance(env, done);
  for (let i=0; i<rounds; i++) {
    {
      const path = await conversation();
      const t = await hold(path, 'order-' + i);
      const second = await enqueue(path, 'Q2');
      const third = await enqueue(path, 'Q3');
      assert.deepEqual(third.items.map(it => it.text), ['Q2','Q3']);
      assert.equal(turns(path).length,1);
      t.release();
      const rows = await done(path, [t.body.text,'Q2','Q3'],2);
      assert.equal(rows[1].item_id, second.receipt.id);
      assert.equal(rows[2].item_id, third.receipt.id);
    }
    {
      const path = await conversation();
      const t = await hold(path,'retry-' + i);
      const input = send('Q2 retry');
      const receipts = await Promise.all(Array.from({length:4},()=>request(queue(path), input)));
      assert.equal(new Set(receipts.map(r=>r.receipt.id)).size, 1);
      assert.equal(receipts[0].items.length,1);
      await request(path + '/turns', input, { status: 409 });
      t.release();
      const rows = await done(path,[t.body.text,input.text]);
      const replay = await request(queue(path), input);
      assert.equal(replay.receipt.turn_id,rows[1].id);
      assert.equal((await request(path + '/turns', input)).id, rows[1].id);
      assert.equal((await request(queue(path),t.body)).receipt.turn_id, t.turn.id);
      await request(queue(path),{ ...input, text:'different' },{ status:409 });
      assert.equal(turns(path).length,2);
    }
    {
      const path = await conversation();
      const t = await hold(path,'sort-' + i);
      await enqueue(path, 'Q2');
      const q = await enqueue(path, 'Q3');
      const ids = q.items.map(item=>item.id).reverse();
      const reorder = () => request(queue(path) + '/reorder', {revision:q.revision,ids});
      const results = await Promise.allSettled([reorder(), reorder()]);
      assert.equal(results.filter(r=>r.status === 'fulfilled').length,1);
      assert.match(String(results.find(r=>r.status==='rejected').reason), /HTTP 409/);
      assert.deepEqual((await request(queue(path))).items.map(item=>item.id),ids);
      t.release();
      await done(path,[t.body.text,'Q3','Q2'],2);
    }
    {
      const path = await conversation();
      const reads = env.readCount();
      const t = await hold(path, 'restart-' + i);
      const queued = controlled('after-restart-' + i);
      const receipt = (await request(queue(path), queued.body)).receipt;
      const next = send('remaining ' + i);
      await request(queue(path), next);
      await restart();
      t.release();
      const paused = await waitQueue(path,'interrupted');
      assert.equal(turns(path).length,1);
      assert.equal(paused.items.length,2);
      assert.equal(paused.predecessor_id, t.turn.id);
      await resume(path, paused);
      await queued.wait();
      const claimed = turns(path);
      assert.equal(claimed.length, 2);
      assert.equal(claimed[1].item_id, receipt.id);
      assert.equal(claimed[1].status, 'running');
      await restart();
      queued.release();
      const again = await waitQueue(path, 'interrupted');
      assert.deepEqual(again.items.map(item => item.text), [next.text]);
      assert.equal(again.predecessor_id, claimed[1].id);
      const replay = await request(queue(path), queued.body);
      assert.equal(replay.receipt.turn_id, claimed[1].id);
      assert.equal(replay.receipt.id, receipt.id);
      assert.equal(turns(path).length, 2);
      const interrupted = await request('/turns/' + claimed[1].id);
      assert.equal(interrupted.can_resume, true);
      await request('/turns/' + claimed[1].id + '/resume', {});
      await until(() => turns(path)[1].status === 'completed', 'explicit checkpoint recovery');
      assert.equal(turns(path).length, 2);
      assert.equal((await request(queue(path))).pause_reason,'interrupted');
      await resume(path, again);
      await done(path,[t.body.text,queued.body.text,next.text],2);
      assert.equal(env.readCount() - reads, 2, 'recovering inference must not replay the completed file read');
    }
  }
  console.log('PASS Q01/Q02/Q06/Q08: FIFO, concurrent POSTs, cross-endpoint retries, CAS, API restarts ×',rounds);
  {
    const path = await conversation();
    const t = await hold(path,'edit');
    const original = send('Q2');
    await request(queue(path), original);
    await enqueue(path, 'Q3');
    let q = await enqueue(path,'Q4');
    const [a,b,c] = q.items.map(i=>i.id);
    for (const ids of [[a,c,b],[c,a,b]]) q = await request(queue(path)+'/reorder',{ids,revision:q.revision});
    q = await request(queue(path)+'/'+b+'?revision='+q.revision,null,{method:'DELETE'});
    await request(queue(path)+'/'+a,{text:'Q2 edited',attachments:[],revision:q.revision},{method:'PATCH'});
    t.release();
    const rows = await done(path,[t.body.text,'Q4','Q2 edited'],2);
    assert.equal((await request(path+'/turns',original)).id,rows[2].id);
    assert.equal((await request(queue(path),original)).receipt.turn_id,rows[2].id);
    for (const endpoint of [path+'/turns', queue(path)]) {
      await request(endpoint,{...original, text:'Q2 edited'},{status:409});
    }
    console.log('PASS Q03: reordered, withdrawn and edited inputs');
  }
  {
    const path = await conversation();
    const t = await request(path+'/turns',send('ask-approval'));
    const prompt = await until(async () => (await request('/approvals?status=pending')).find(it=>it.turn_id===t.id),'approval');
    await enqueue(path,'after approval');
    assert.equal((await request('/turns/'+t.id)).status,'waiting_approval');
    assert.equal(turns(path).length,1);
    await request('/approvals/'+prompt.id+'/decision',{decision:'allow_once',answer:'继续'});
    await done(path,['ask-approval','after approval']);
    console.log('PASS Q04: no dispatch while waiting for approval');
  }
  for (const reason of ['failed','cancelled']) {
    const path = await conversation();
    const t = await hold(path,reason);
    await enqueue(path,'after '+reason);
    if (reason === 'cancelled') await request('/turns/'+t.turn.id+'/cancel',{});
    t.release(reason==='failed'?'fail':'ok');
    const paused = await waitQueue(path,reason);
    assert.equal(turns(path).length,1);
    assert.equal(paused.items.length,1);
    await resume(path,paused);
    await done(path,[t.body.text,'after '+reason]);
    console.log('PASS Q05: paused after',reason);
  }
  {
    const path = await conversation();
    const t = await hold(path,'attachment');
    const file = await upload('delete.txt');
    const q = await request(queue(path), {...send('Q2'),attachments:[file.id]});
    await request('/files/'+file.id,null,{method:'DELETE'});
    await request(queue(path),null,{token:bob.token,status:404});
    await request(queue(path)+'/'+q.receipt.id+'?revision='+q.revision,null,{method:'DELETE',token:bob.token,status:404});
    t.release();
    const paused = await waitQueue(path,'attachment');
    assert.equal(paused.blocked_item_id,q.receipt.id);
    assert.equal(paused.items[0].attachments[0].name,null);
    const replacement = await upload('replacement.txt');
    const fixed = await request(queue(path)+'/'+q.receipt.id,
      {text:'Q2',revision:paused.revision,attachments:[replacement.id]},{method:'PATCH'});
    await resume(path,fixed);
    const rows = await done(path,[t.body.text,'Q2']);
    assert.match(rows[1].content,/replacement\.txt/);
    await request('/files/'+replacement.id,null,{method:'DELETE',status:409});
    console.log('PASS Q07: private files, removed attachment blocks, replacement attached');
  }
  {
    const path = await conversation();
    const other = await conversation();
    const t = await hold(other,'capacity');
    const q = await enqueue(path,'capacity freed');
    assert.equal((await request(queue(path))).revision,q.revision);
    assert.equal(turns(path).length,0);
    t.release();
    await done(path,['capacity freed']);
    assert.equal(turns(other)[0].status,'completed');
    console.log('PASS Q09: another conversation releases capacity');
  }
  {
    const path = await conversation();
    const other = await conversation();
    const q = await enqueue(path, '旧内容 @slow.txt');
    try {
      await until(() => env.preview.ready, 'locked preview fixture');
      const t = await hold(other, 'while-preparing');
      const fixed = await request(queue(path)+'/'+q.receipt.id, {
        revision:q.revision,text:'重新核对后的内容',attachments:[],
      },{method:'PATCH'});
      assert.equal(fixed.revision, q.revision+1);
      assert.equal(turns(path).length,0);
      t.release();
    } finally { env.preview.resolve(); }
    const rows = await done(path,['重新核对后的内容']);
    assert.equal(rows[0].item_id, q.receipt.id);
    assert.equal(calls.includes('旧内容 @slow.txt'),false);
    console.log('PASS Q03/Q09: slow reference preparation permits edits and other turns, stale content discarded');
  }
  {
    const path = await conversation();
    const t = await request(path+'/turns', send('ask-rollback'));
    const prompt = await until(async () => (await request('/approvals?status=pending')).find(it=>it.turn_id===t.id),'pending approval');
    await enqueue(path, '尚未执行');
    await restart(true, { dispatch: false, userIds: [env.alice.user_id] });
    const frozen = await request(queue(path));
    assert.equal(frozen.enabled, true);
    assert.equal(frozen.dispatch_enabled, false);
    const other = await request('/conversations', {}, bob);
    const beta = '/conversations/' + other.id + '/queue';
    assert.equal((await request(beta, null, bob)).enabled, false);
    await request(beta, send('未获试用资格'), { token: bob.token, status: 403 });
    await restart(false);
    const closed = await request(queue(path));
    assert.equal(closed.enabled, false);
    assert.deepEqual(closed.items, frozen.items);
    await request(queue(path), send('已停用'), {status:403});
    await request('/approvals/'+prompt.id+'/decision',{decision:'allow_once', answer:'继续'});
    await until(() => turns(path)[0].status === 'completed', 'approval with queue disabled');
    assert.equal(turns(path).length, 1);
    if (options['api-only']) {
      await request(queue(path)+'?revision='+closed.revision,null,{method:'DELETE'});
    } else {
      const tab = await env.page(path, false);
      await tab.getByText('排队已关闭，仍可撤回').waitFor();
      await button(tab,'第 1 条更多操作').click();
      assert.equal(await button(tab,'编辑第 1 条').count(),0);
      await button(tab,'撤回第 1 条').click();
      await tab.getByRole('region',{name:'待发消息'}).waitFor({state:'hidden'});
      await tab.close();
    }
    const old = await request(path + '/turns', send('普通发送'));
    await until(async () => (await request('/turns/'+old.id)).status === 'completed', 'direct send after rollback');
    const recovery = await conversation();
    const recover = await hold(recovery,'disabled');
    await restart(false);
    recover.release();
    assert.equal((await request('/turns/' + recover.turn.id)).can_resume, true);
    await request('/turns/'+recover.turn.id+'/resume',{});
    await done(recovery,[recover.body.text],0);
    await restart(true, { userIds: [env.alice.user_id] });
    assert.deepEqual((await request(queue(path))).items, []);
    assert.equal((await request(beta, null, bob)).enabled, false);
    assert.equal(turns(path).length,2);
    console.log('PASS rollout: single test user, independent dispatch switch, disabled approval, withdrawal, direct send and checkpoint recovery');
  }
  if (!options['api-only']) await browserAcceptance(env, done);
}

if (options.baseline) await fixture(baseline, false);
else await fixture(acceptance);

async function browserAcceptance({ conversation, page, request, hold, controlled, output, upload }, done) {
  const submit = tab => button(tab, '排到后面');
  const panel = tab => tab.getByRole('region', { name: '待发消息' });
  async function add(tab, text) {
    await box(tab).fill(text);
    if (await tab.evaluate(() => matchMedia('(pointer: coarse)').matches)) await submit(tab).click();
    else await box(tab).press('Enter');
    await until(async () => await box(tab).inputValue() === '' && (await button(tab,'停止').isVisible() || await tab.locator('.ws-composer button[type=submit]:disabled').isVisible()), 'submitted ' + text);
  }
  async function expanded(tab) {
    await panel(tab).locator('.ws-queue-row').first().waitFor();
  }
  async function more(tab,n=1) {
    await button(tab,'第 '+n+' 条更多操作').click();
    await tab.getByRole('group',{name:'消息操作'}).waitFor();
  }
  async function order(tab, expected) {
    await until(async () => {
      const rows = await panel(tab).locator('.ws-queue-content').allTextContents();
      return JSON.stringify(rows) === JSON.stringify(expected);
    }, 'visible queue: ' + expected.join(' → '));
  }
  async function checkQueueStart(tab) {
    const queue = panel(tab);
    const bounds = await queue.boundingBox();
    const row = await queue.locator('.ws-queue-row').first().boundingBox();
    assert.ok(row.y - bounds.y <= 4, 'first message begins at the top of the queue');
    assert.equal(await button(queue, '暂停队列').count(), 0);
    assert.equal(await button(queue, '展开待发列表').count(), 0);
    const status = await queue.getByRole('status').boundingBox();
    assert.ok(status.width <= 1 && status.height <= 1, 'queue count is only announced');
  }
  async function screenshot(tab, name) {
    const fit = await tab.evaluate(() => {
      const viewport = document.documentElement.clientWidth;
      const dock = document.querySelector('.ws-composer-dock');
      return document.documentElement.scrollWidth <= viewport && dock.scrollWidth <= dock.clientWidth
        && [...document.querySelectorAll('.ws-queue button,.ws-composer-row button')].every(node => {
          const box = node.getBoundingClientRect();
          return box.left >= 0 && box.right <= viewport + 1;
        });
    });
    assert.ok(fit, 'Queue must fit viewport: '+name);
    await tab.screenshot({path:join(output, 'queue-'+name+'.png'), animations:'disabled'});
  }
  {
    const a=await conversation(), b=await conversation();
    const tab=await page(a);
    const visit=async path=>{
      await tab.goto(new URL(path,tab.url()).href);
      await box(tab).waitFor();
    };
    const uploaded=tab.waitForResponse(r=>r.url().endsWith('/v1/files') && r.request().method()==='POST');
    await tab.getByLabel('上传对话附件').setInputFiles({name:'参考.txt',mimeType:'text/plain',buffer:Buffer.from('private text')});
    const saved=await (await uploaded).json();
    await button(tab,'移除 参考.txt').waitFor();
    await box(tab).fill('金额保留两位');
    await box(tab).selectText();
    await tab.keyboard.press('Home');
    await tab.keyboard.press('Shift+ArrowRight');
    await tab.keyboard.press('Shift+ArrowRight');
    await visit(b);
    assert.equal(await box(tab).inputValue(),'');
    assert.equal(await button(tab,'移除 参考.txt').count(),0);
    await box(tab).fill('另一条草稿');
    await visit(a);
    await button(tab,'移除 参考.txt').waitFor();
    assert.equal(await box(tab).inputValue(),'金额保留两位');
    assert.deepEqual(await box(tab).evaluate(e=>[e.selectionStart,e.selectionEnd]),[0,2]);
    await tab.context().setOffline(true);
    await box(tab).fill('断线时修改的草稿');
    await tab.context().setOffline(false);
    await tab.reload();
    assert.equal(await box(tab).inputValue(),'断线时修改的草稿');
    await button(tab,'移除 参考.txt').waitFor();
    await request('/files/'+saved.id,null,{method:'DELETE'});
    await tab.reload();
    await button(tab,'重新选择 参考.txt').waitFor();
    assert.ok(await button(tab,'发送').isDisabled());
    await button(tab,'移除 参考.txt').click();
    await visit(b);
    assert.equal(await box(tab).inputValue(),'另一条草稿');
    const bots=await request('/bots');
    assert.ok(bots.length>=2);
    const first=tab.getByRole('textbox',{name:'任务内容',exact:true});
    const openHome=async i=>{
      await tab.goto(new URL('/?bot='+encodeURIComponent(bots[i].id),tab.url()).href);
      await tab.getByRole('heading',{name:'开始一项工作'}).waitFor();
    };
    const botsReady=Promise.withResolvers();
    const waitForBots=async route=>{
      await botsReady.promise;
      await route.continue();
    };
    await tab.route('**/v1/bots',waitForBots);
    await tab.goto(new URL('/?bot='+encodeURIComponent(bots[0].id),tab.url()).href);
    try {
      await tab.getByText('正在打开对话…',{exact:true}).waitFor();
      assert.equal(await first.count(),0);
    } finally { botsReady.resolve(); }
    await first.waitFor();
    await tab.unroute('**/v1/bots',waitForBots);
    await first.fill('准备发给第一位助手');
    await openHome(1);
    assert.equal(await first.inputValue(),'');
    await first.fill('给第二位助手的草稿');
    await openHome(0);
    assert.equal(await first.inputValue(),'准备发给第一位助手');
    const localDraftCount=()=>tab.evaluate(()=>Object.keys(localStorage).filter(k=>k.startsWith('wency.draft.')).length);
    assert.equal(await localDraftCount(),4);
    await tab.getByRole('link', { name: '设置', exact: true }).click();
    await button(tab,'退出登录').click();
    const logout=tab.getByRole('dialog',{name:'退出登录？'});
    await logout.waitFor();
    assert.equal(await localDraftCount(),4);
    await button(logout,'退出登录').click();
    await tab.waitForURL('**/login');
    assert.equal(await localDraftCount(),0);
    await visit(a);
    assert.equal(await box(tab).inputValue(),'');
    await tab.close();
    console.log('PASS UX02.1 switch chat and new-chat Bot, caret, offline editing, missing attachment and logout');
  }
  {
    const path=await conversation(),tab=await page(path);
    const ids=[];
    await tab.route('**/v1'+path+'/turns',async r=>{
      ids.push(r.request().postDataJSON().client_msg_id);
      if(ids.length===1)return r.abort('connectionfailed');
      const saved=await r.fetch();
      assert.equal(saved.status(),202);
      await r.fulfill({status:503,json:{detail:'response lost'}});
    });
    await box(tab).fill('首次发送重试');
    await button(tab,'发送').click();
    await button(tab,'重试上条').waitFor();
    await box(tab).fill('下一条文字');
    await tab.reload();
    await button(tab,'重试上条').click();
    await tab.getByLabel('对话消息').getByText('首次发送重试',{exact:true}).waitFor();
    await until(()=>button(tab,'发送').isEnabled(),'receipt recovered');
    assert.equal(ids.length,2);
    assert.equal(ids[0],ids[1]);
    assert.equal(await box(tab).inputValue(),'下一条文字');
    assert.equal(await button(tab,'重试上条').count(),0);
    await done(path,['首次发送重试'],0);
    await tab.close();
    console.log('PASS UX02.2 confirmed miss, manual retry after reload, lost acknowledgement, one turn');
  }
  {
    const path=await conversation(),tab=await page(path,false);
    const uploaded=tab.waitForResponse(r=>r.url().endsWith('/v1/files') && r.request().method()==='POST');
    await tab.getByLabel('上传对话附件').setInputFiles({name:'待补充.txt',mimeType:'text/plain',buffer:Buffer.from('my draft')});
    const saved=await (await uploaded).json();
    await button(tab,'移除 待补充.txt').waitFor();
    await tab.getByLabel('上传对话附件').setInputFiles({name:'仍可用.txt',mimeType:'text/plain',buffer:Buffer.from('valid file')});
    await button(tab,'移除 仍可用.txt').waitFor();
    await box(tab).fill('提取附件要点');
    let count=0;
    await tab.route('**/v1'+path+'/turns',r=>{count++;return r.abort('connectionfailed');});
    await button(tab,'发送').click();
    await button(tab,'重试上条').waitFor();
    await request('/files/'+saved.id,null,{method:'DELETE'});
    await tab.reload();
    await tab.getByText(/上条附件待更新/).waitFor();
    assert.equal(await button(tab,'重试上条').count(),0);
    await button(tab,'取回编辑').click();
    await button(tab,'重新选择 待补充.txt').waitFor();
    assert.equal(await box(tab).inputValue(),'提取附件要点');
    assert.ok(await button(tab,'发送').isDisabled());
    await screenshot(tab,'ux02-recover-file');
    const pick=tab.waitForEvent('filechooser');
    await button(tab,'重新选择 待补充.txt').click();
    await (await pick).setFiles({name:'补充材料.txt',mimeType:'text/plain',buffer:Buffer.from('new version')});
    await button(tab,'移除 补充材料.txt').waitFor();
    await tab.reload();
    await button(tab,'移除 补充材料.txt').waitFor();
    assert.deepEqual(await tab.locator('.ws-materials .ws-file-meta > span').allTextContents(),['补充材料.txt','仍可用.txt']);
    assert.equal(await box(tab).inputValue(),'提取附件要点');
    await until(()=>button(tab,'发送').isEnabled(),'replacement ready');
    assert.equal(count,1);
    await screenshot(tab,'ux02-replaced-file');
    await tab.close();
    console.log('PASS UX02.3 deleted attachment after a confirmed miss, replace in place, original order, other file and text retained on reload without replay');
  }
  for (let i=0; i<rounds; i++) {
    const path = await conversation();
    const t = await hold(path,'windows-'+i);
    const pc = await page(path);
    const phone = await page(path,false);
    await button(pc,'停止').waitFor();
    await button(phone,'停止').waitFor();
    const first = '检查文档中的引用';
    const second = '整理下一步要处理的问题';
    await box(pc).fill('输入法选词');
    await box(pc).dispatchEvent('keydown', { key:'Enter', code:'Enter', isComposing:true });
    assert.equal(await box(pc).inputValue(),'输入法选词');
    await box(pc).press('Shift+Enter');
    assert.equal(await box(pc).inputValue(),'输入法选词\n');
    await add(pc, first);
    await expanded(phone);
    await add(phone, second);
    await expanded(pc);
    for (const tab of [pc,phone]) await order(tab,[first,second]);
    if (!i) {
      await checkQueueStart(pc);
      await checkQueueStart(phone);
      await screenshot(pc,'desktop');
      await screenshot(phone,'mobile');
      await checkQueueStart(phone);
      await screenshot(phone,'narrow');
      await more(phone);
      await button(phone,'收起待发列表').click();
      const expand = button(phone,'展开待发列表');
      assert.equal(await expand.innerText(),'展开待发列表');
      await screenshot(phone,'collapsed');
      await expand.click();
      await order(phone,[first,second]);
      await checkQueueStart(phone);
    }
    const endpoint = '**/v1'+path+'/queue/reorder';
    let arrivals = 0;
    const gate = Promise.withResolvers();
    const statuses = [];
    for (const tab of [pc,phone]) {
      await tab.route(endpoint, async route => {
        if (++arrivals === 2) gate.resolve();
        await gate.promise;
        const response = await route.fetch();
        statuses.push(response.status());
        await route.fulfill({response});
      });
    }
    await Promise.all([more(pc),more(phone,2)]);
    await Promise.all([button(pc, '下移第 1 条').click(),button(phone,'上移第 2 条').click()]);
    await until(()=>statuses.length===2, 'two reorder responses');
    assert.deepEqual(statuses.sort(),[200,409]);
    await until(async()=> (await pc.locator('.ws-queue-problem').count()) + (await phone.locator('.ws-queue-problem').count()) === 1,'visible version conflict');
    for (const tab of [pc,phone]) await order(tab,[second,first]);
    await phone.context().setOffline(true);
    await more(pc,2);
    await button(pc,'编辑第 2 条').click();
    await pc.getByLabel('待发内容').fill('核对来源');
    await button(pc,'保存修改').click();
    await order(pc,[second,'核对来源']);
    await phone.context().setOffline(false);
    await phone.evaluate(()=>window.dispatchEvent(new Event('online')));
    await order(phone,[second,'核对来源']);
    await pc.close();
    await phone.close();
    t.release();
    await done(path,[t.body.text,second,'核对来源'],2);
  }
  console.log('PASS Q01/Q06: browser race, conflict, offline sync, page closure ×',rounds);
  {
    const path = await conversation();
    const t = await hold(path,'keyboard');
    await request(path+'/queue',send('甲'));
    await request(path+'/queue',send('乙'));
    const pc = await page(path);
    await order(pc,['甲','乙']);
    const summary = button(pc,'第 1 条更多操作');
    const focused = node => node.evaluate(el=>el === document.activeElement);
    await summary.focus();
    await pc.keyboard.press('Space');
    const edit = button(pc,'编辑第 1 条');
    await until(()=>focused(edit),'keyboard opens actions');
    await pc.keyboard.press('Escape');
    assert.ok(await focused(summary));
    await pc.keyboard.press('Space');
    await until(()=>focused(edit),'reopen actions');
    await pc.keyboard.press('Enter');
    const dialog = pc.getByRole('dialog',{ name:'编辑待发消息' });
    await dialog.waitFor();
    await until(()=>dialog.evaluate(el=>el.contains(document.activeElement)),'edit dialog receives focus');
    await pc.keyboard.press('Escape');
    await dialog.waitFor({state:'hidden'});
    assert.ok(await focused(summary), 'escape should restore the menu button');
    await pc.keyboard.press('Space');
    await until(()=>focused(edit),'menu focus after editing');
    await pc.keyboard.press('Tab');
    assert.ok(await focused(button(pc,'下移第 1 条')));
    await pc.keyboard.press('Enter');
    await order(pc,['乙','甲']);
    assert.equal(await panel(pc).getByRole('status').textContent(),'待发 2 条，下一条 乙');
    await more(pc);
    await button(pc,'收起待发列表').click();
    const expand = button(pc,'展开待发列表');
    assert.equal(await expand.innerText(),'展开待发列表');
    await expand.press('Enter');
    await order(pc,['乙','甲']);
    await checkQueueStart(pc);
    await pc.close();
    t.release();
    await done(path,[t.body.text,'乙','甲'],2);
    console.log('PASS Q10: keyboard reorder, accessible sequence, edit dialog focus and Escape');
  }
  {
    const path = await conversation();
    const t = await hold(path,'finish-before-post');
    const pc = await page(path);
    await button(pc,'停止').waitFor();
    const release = Promise.withResolvers();
    let posts = 0;
    let direct = 0;
    pc.on('request', req => {
      if (req.method() === 'POST' && req.url().endsWith(path + '/turns')) direct++;
    });
    await pc.route('**/v1'+path+'/queue', async route => {
      if (route.request().method() === 'POST') {
        posts++;
        await release.promise;
      }
      await route.continue();
    });
    try {
      await box(pc).fill('完成后到达');
      await box(pc).press('Enter');
      await until(() => posts === 1, 'delayed POST');
      t.release();
      await until(async () => (await request('/turns/'+t.turn.id)).status === 'completed','T1 finishes before POST');
    } finally { release.resolve(); }
    await done(path,[t.body.text,'完成后到达']);
    await pc.getByLabel('对话消息').getByText('完成后到达',{exact:true}).waitFor();
    assert.equal(posts,1);
    assert.equal(direct,0);
    await pc.close();
    console.log('PASS Q01 boundary: T1 completed in flight, one deferred POST, no direct fallback');
  }
  {
    const path = await conversation();
    const t = await hold(path,'late-withdrawal');
    const next = controlled('claimed-before-delete');
    const q = await request(path+'/queue',next.body);
    await request(path+'/queue',send('核对后执行'));
    const pc = await page(path);
    await expanded(pc);
    const release = Promise.withResolvers();
    let arrived = false;
    await pc.route('**/v1'+path+'/queue/'+q.receipt.id+'?*', async route => {
      arrived = true;
      await release.promise;
      await route.continue();
    });
    let claimed;
    try {
      await button(pc,'撤回第 1 条').click();
      await until(()=>arrived,'withdrawal in flight');
      t.release();
      await next.wait();
      claimed = (await request(path+'/queue',next.body)).receipt.turn_id;
      await pc.locator('#turn-'+claimed).waitFor();
    } finally { release.resolve(); }
    const link = pc.getByRole('link',{name:'查看对应消息'});
    await link.click();
    assert.equal(new URL(pc.url()).hash, '#turn-'+claimed);
    assert.equal((await request('/turns/'+claimed)).status,'running');
    await button(pc,'知道了').click();
    await button(pc,'停止').click();
    await pc.getByText('上一项已停止，队列已暂停').waitFor();
    assert.equal((await request('/turns/'+claimed)).status,'cancelled');
    next.release();
    await button(pc,'继续队列').click();
    await button(pc,'确认继续').click();
    await done(path,[t.body.text,next.body.text,'核对后执行'],2);
    await pc.close();
    console.log('PASS Q05: late withdraw links to the claimed turn, which remains visible and stoppable');
  }
  {
    const path = await conversation();
    const t = await hold(path,'paused-failure');
    await request(path+'/queue',send('等我核对后再做'));
    const pc = await page(path);
    await more(pc);
    await button(pc,'暂停队列').click();
    await pc.getByText('已暂停派发',{exact:true}).waitFor();
    await button(pc,'继续队列').click();
    await button(pc,'确认继续').waitFor();
    t.release('fail');
    await pc.getByText('上一项失败，队列已暂停',{exact:true}).waitFor();
    const stale = pc.waitForResponse(res=>res.url().endsWith(path+'/queue/resume'));
    await button(pc,'确认继续').click();
    assert.equal((await stale).status(),409);
    await pc.getByRole('alert').filter({hasText:'待发列表已更新，请按最新顺序继续操作'}).waitFor();
    const snapshot = await request(path+'/queue');
    assert.equal(snapshot.pause_reason,'failed');
    assert.equal(snapshot.items.length,1);
    await button(pc,'知道了').click();
    await button(pc,'继续队列').click();
    await button(pc,'确认继续').click();
    await done(path,[t.body.text,'等我核对后再做']);
    await pc.close();
    console.log('PASS Q05: failure while manually paused invalidates an already open confirmation');
  }
  {
    const path = await conversation();
    const t = await hold(path,'manual-pause');
    const phone = await page(path,false);
    await button(phone,'停止').waitFor();
    await add(phone,'列风险');
    await expanded(phone);
    await more(phone);
    await button(phone,'暂停队列').click();
    await phone.getByText('已暂停派发',{exact:true}).waitFor();
    await add(phone,'翻译');
    await order(phone,['列风险','翻译']);
    await add(phone,'写摘要');
    await order(phone,['列风险','翻译','写摘要']);
    assert.equal(await phone.locator('.ws-queue-note').count(),0);
    t.release();
    await until(async () => (await request('/turns/'+t.turn.id)).status === 'completed', 'T1 unaffected by manual pause');
    const messages = await request(path+'/messages');
    const reply = messages.messages.findLast(message => message.role === 'assistant');
    await request(path+'/messages/'+reply.seq+'/regenerate', {}, {status:409});
    assert.deepEqual((await request(path+'/messages')).messages,messages.messages);
    await more(phone,3);
    await button(phone,'上移第 3 条').click();
    await order(phone,['列风险','写摘要','翻译']);
    await more(phone,2);
    await button(phone,'上移第 2 条').click();
    await order(phone,['写摘要','列风险','翻译']);
    await button(phone,'撤回第 3 条').click();
    await order(phone,['写摘要','列风险']);
    await more(phone,2);
    await button(phone,'编辑第 2 条').click();
    await phone.getByLabel('待发内容').fill('列出前三个风险');
    await button(phone,'保存修改').click();
    await order(phone,['写摘要','列出前三个风险']);
    await phone.reload();
    await expanded(phone);
    await order(phone,['写摘要','列出前三个风险']);
    await screenshot(phone,'paused');
    await button(phone,'继续队列').click();
    await button(phone,'确认继续').click();
    await done(path,[t.body.text,'写摘要','列出前三个风险'],2);
    await phone.close();
    console.log('PASS Q03: manual pause, mobile reorder, withdraw, edit, reload and explicit resume');
  }
  {
    const path = await conversation();
    const t = await hold(path,'full');
    for (let i=0; i<20; i++) await request(path+'/queue', send('待发 '+i));
    const pc = await page(path);
    await button(pc,'停止').waitFor();
    await box(pc).fill('第 21 条草稿');
    await submit(pc).click();
    await pc.getByText('每个会话最多保留 20 条待发消息',{exact:true}).waitFor();
    assert.equal(await box(pc).inputValue(),'第 21 条草稿');
    await expanded(pc);
    await more(pc);
    await button(pc,'全部撤回').click();
    await button(pc,'确认撤回').click();
    await panel(pc).waitFor({state:'hidden'});
    assert.equal(await box(pc).inputValue(),'第 21 条草稿');
    assert.equal((await request(path+'/queue')).items.length,0);
    assert.equal((await request('/turns/'+t.turn.id)).status,'running');
    await submit(pc).click();
    await panel(pc).waitFor();
    t.release();
    await done(path,[t.body.text,'第 21 条草稿']);
    await pc.close();
    console.log('PASS capacity: draft retained at 20 items, clear leaves running job intact, retry accepted');
  }
  for (let i=0; i<rounds; i++) {
    const path = await conversation();
    const t = await hold(path,'mobile-'+i);
    const phone = await page(path,false);
    await button(phone,'停止').waitFor();
    await box(phone).fill('手机输入');
    await box(phone).dispatchEvent('keydown',{ key:'Enter', code:'Enter', isComposing:true });
    assert.equal(await box(phone).inputValue(),'手机输入');
    await box(phone).press('Shift+Enter');
    assert.equal(await box(phone).inputValue(),'手机输入\n');
    const endpoint = '**/v1'+path+'/queue';
    {
      let committed = false;
      const release = Promise.withResolvers();
      const requests = [];
      await phone.route(endpoint, async route => {
        if (route.request().method() !== 'POST') return route.continue();
        requests.push(route.request().postDataJSON());
        if (requests.length > 1) return route.continue();
        const response = await route.fetch();
        assert.ok(response.ok(), 'POST must commit before connection loss');
        committed = true;
        await release.promise;
        await route.fulfill({status:503,json:{detail:'模拟响应丢失'}});
      });
      await phone.getByLabel('上传对话附件').setInputFiles({
        name:'手机验收.txt',mimeType:'text/plain',buffer:Buffer.from('mobile-'+i),
      });
      await button(phone,'移除 手机验收.txt').waitFor();
      await box(phone).fill('带附件的排队任务 '+i);
      await submit(phone).click();
      await until(() => committed, 'server commit before lost response');
      assert.ok(await button(phone,'停止').isEnabled());
      await box(phone).fill('下一份新草稿');
      release.resolve();
      await until(()=>submit(phone).isEnabled(), 'resolved without resending');
      assert.equal(await box(phone).inputValue(),'下一份新草稿');
      if (!i) await screenshot(phone,'retry');
      assert.equal(await button(phone,'重试上条').count(),0);
      assert.equal(requests.length,1);
      assert.equal(requests[0].attachments.length,1);
      assert.equal(await box(phone).inputValue(),'下一份新草稿');
      const saved = await request(path+'/queue');
      assert.equal(saved.items.length,1);
      assert.equal(saved.items[0].attachments[0].name,'手机验收.txt');
      await phone.unroute(endpoint);
    }
    await button(phone, '添加与工具').click();
    await button(phone,'停止任务').click();
    await phone.getByText('上一项已停止，队列已暂停').waitFor();
    t.release();
    await phone.reload();
    await button(phone,'继续队列').click();
    await button(phone,'确认继续').click();
    const rows = await done(path,[t.body.text,'带附件的排队任务 '+i]);
    assert.match(rows[1].content,/手机验收\.txt/);
    await phone.close();
  }
  console.log('PASS Q02/Q05/Q10: independent mobile conversations, IME, newline, file, ambiguous receipt, typing, cancel/resume ×',rounds);
  {
    const path = await conversation();
    const t = await hold(path,'tombstone');
    const pc = await page(path);
    await button(pc,'停止').waitFor();
    const requests = [];
    await pc.route('**/v1'+path+'/queue', async route => {
      if (route.request().method() !== 'POST') return route.continue();
      requests.push(route.request().postDataJSON());
      if (requests.length > 1) return route.continue();
      const snapshot = await (await route.fetch()).json();
      await request(path+'/queue/'+snapshot.receipt.id+'?revision='+snapshot.revision,null,{method:'DELETE'});
      await route.fulfill({status:503,json:{detail:'上次提交未确认'}});
    });
    await box(pc).fill('已撤回的任务');
    await submit(pc).click();
    await pc.getByText('上条消息已撤回。',{exact:true}).waitFor();
    assert.equal(requests.length,1);
    assert.equal((await request(path+'/queue')).items.length,0);
    assert.equal(await box(pc).inputValue(),'已撤回的任务');
    await submit(pc).click();
    await panel(pc).waitFor();
    assert.notEqual(requests[0].client_msg_id, requests[1].client_msg_id);
    t.release();
    await done(path,[t.body.text,'已撤回的任务']);
    await pc.close();
    console.log('PASS Q02: a withdrawal during lost acknowledgement stays withdrawn until a fresh submission');
  }
  {
    const path = await conversation();
    const t = await hold(path,'files');
    const phone = await page(path,false);
    const file = await upload('失效.txt');
    await request(path+'/queue',{...send('确认附件'),attachments:[file.id]});
    await expanded(phone);
    await request('/files/'+file.id,null,{method:'DELETE'});
    t.release();
    await phone.getByText('附件待更新，可编辑或撤回该条').waitFor();
    await panel(phone).getByRole('img',{name:'附件待更新'}).waitFor();
    await more(phone,1);
    await button(phone,'编辑第 1 条').click();
    await button(phone,'移除 待更新的附件').click();
    await phone.getByLabel('上传待发附件').setInputFiles({name:'新文件.txt',mimeType:'text/plain',buffer:Buffer.from('new')});
    await button(phone,'移除 新文件.txt').waitFor();
    await button(phone,'保存修改').click();
    await button(phone,'继续队列').click();
    await button(phone,'确认继续').click();
    const rows = await done(path,[t.body.text,'确认附件']);
    assert.match(rows[1].content,/新文件\.txt/);
    await phone.close();
    console.log('PASS Q07: edit and replace a missing attachment on mobile');
  }
  {
    const path = await conversation();
    const t = await request(path+'/turns',send('ask-web'));
    const pc = await page(path);
    await button(pc,'停止').waitFor();
    await add(pc,'审批后执行');
    await panel(pc).waitFor();
    await pc.reload();
    await pc.getByRole('region',{name:'需要你回答'}).waitFor();
    await panel(pc).waitFor();
    assert.equal((await request('/turns/'+t.id)).status,'waiting_approval');
    const prompt = (await request('/approvals?status=pending')).find(it=>it.turn_id===t.id);
    await request('/approvals/'+prompt.id+'/decision',{decision:'allow_once',answer:'继续'});
    await done(path,['ask-web','审批后执行']);
    await pc.close();
    console.log('PASS Q04: reload retains the approval and the separate queue');
  }
}
