import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { complete, fixture, until } from './upgrade-fixture.mjs';

let pending;
let output;
const engine = {
  realExecutor: true, browser: true, commands: new Set(['cat', 'pwd']),
  apiEnv: () => ({ BROWSER_ENABLED: '1', APPROVE_ALL_SHELL: '1' }),
  releaseAll() {},
  async onRequest(messages, res) {
    const index = messages.findLastIndex(m => m.role === 'user');
    const result = messages.slice(index + 1).find(m => m.role === 'tool');
    if (result || !pending) {
      if (result) output = result.content;
      complete(res, '已处理');
      return true;
    }
    const delta = { tool_calls: [{ id: randomUUID(), index: 0, type: 'function', function: pending }] };
    pending = null;
    res.writeHead(200, { 'content-type': 'text/event-stream' });
    res.end('data: ' + JSON.stringify({ choices: [{ index: 0, delta, finish_reason: 'tool_calls' }] }) + '\n\ndata: [DONE]\n\n');
    return true;
  },
};

await fixture(async ctx => {
  const { request, conversation, dev, alice, root } = ctx;
  await request('/bots/' + dev.id + '/settings', {
    allowed_tools: ['cronjob', 'todo', 'skill_manage', 'skill_view', 'shell', 'process', 'browser', 'write_file', 'move_file'],
    approval_mode: 'strict', approval_enabled: true, model_provider: 'openai', model: 'queue-fixture',
  }, { method: 'PUT' });
  let chat = await conversation('检查技能');
  async function wait(id, expected, decided) {
    await until(async () => {
      const turn = await request('/turns/' + id);
      if (decided && turn.status === 'waiting_approval') {
        const current = await request('/approvals?status=all&turn_id=' + id);
        assert.equal(current.length, 1);
        assert.equal(current[0].id, decided);
        assert.notEqual(current[0].status, 'pending');
        return false;
      }
      if (['completed', 'failed', 'waiting_approval'].includes(turn.status)) {
        assert.equal(turn.status, expected, JSON.stringify({ expected, output, error: turn.error }));
        return true;
      }
    }, expected, 25000);
  }
  async function run(name, args, decision, before, allowError = false) {
    pending = { name, arguments: JSON.stringify(args) };
    output = null;
    const turn = await request(chat + '/turns', { text: '核对 ' + name + ' ' + (args.action ?? args.path ?? ''), client_msg_id: randomUUID() });
    await wait(turn.id, decision ? 'waiting_approval' : 'completed');
    const fetchApprovals = () => request('/approvals?status=all&turn_id=' + turn.id);
    const approvals = decision ? await until(async () => {
      const rows = await fetchApprovals();
      return rows.length && rows;
    }, name + ' approval') : await fetchApprovals();
    assert.equal(approvals.length, decision ? 1 : 0, name);
    if (decision) {
      const [item] = approvals;
      assert.equal(item.risk, 'high');
      assert.equal(item.allow_key, null);
      assert.equal(item.action._wency_effect, undefined);
      await before?.(item);
      await request('/approvals/' + item.id + '/decision', { decision, version: item.version });
      await wait(turn.id, 'completed', item.id);
    }
    assert.ok(output, name + ' ' + args.action);
    if (!allowError && decision !== 'deny') assert.doesNotMatch(output, /"error"\s*:/, name + ' ' + output.slice(0, 240));
    return output;
  }
  const skill = { action: 'create', name: 'brief', description: '摘要', content: 'original' };
  await run('skill_manage', skill);
  assert.match(await run('skill_manage', { ...skill, content: 'second' }, null, null, true), /同名技能/);
  await run('skill_manage', { ...skill, action: 'update', content: 'third' }, 'deny');
  assert.match(await run('skill_view', { name: 'brief' }), /original/);
  console.log('PASS skill creation, duplicate protection and refusal');
  chat = await conversation('核对工作区');
  const path = join(root, 'workspaces', alice.user_id, 'a.txt');
  await run('write_file', { path: 'a.txt', content: 'first' });
  await run('write_file', { path: 'a.txt', content: 'first line' });
  assert.equal(await readFile(path, 'utf8'), 'first line');
  await run('write_file', { path: 'a.txt', content: 'overwrite', _wency_effect: { kind: 'new' } }, 'allow_once', () => writeFile(path, 'changed'), true);
  assert.equal(await readFile(path, 'utf8'), 'changed');
  await run('move_file', { from: 'a.txt', to: 'b.txt' });
  await run('write_file', { path: 'a.txt', content: 'saved' });
  await run('move_file', { from: 'b.txt', to: 'a.txt' }, 'deny');
  assert.equal(await readFile(path, 'utf8'), 'saved');
  await run('move_file', { from: 'b.txt', to: 'a.txt' }, 'allow_once');
  assert.equal(await readFile(path, 'utf8'), 'changed');
  console.log('PASS new, append, stale overwrite, forged metadata and move with and without a collision');
  chat = await conversation('核对清单');
  const add = content => run('todo', { action: 'add', content });
  await run('todo', { action: 'clear' });
  await add('one');
  assert.equal(JSON.parse(await run('todo', { action: 'clear' })).removed, 1);
  await add('second');
  await add('third');
  assert.equal(JSON.parse(await run('todo', { action: 'clear', _wency_effect: { count: 0 } }, 'allow_once')).removed, 2);
  console.log('PASS empty, single and bulk clear');
  chat = await conversation('核对计划审批');
  await run('cronjob', { action: 'create', prompt: '整理记录', enabled: true, schedule: 'every 1m' });
  const [job] = await request('/jobs');
  assert.equal(job.enabled, true);
  assert.equal(job.schedule, 'every 1m');
  await run('cronjob', { action: 'update', job_id: job.id, schedule: 'every 30s', max_retries: 2, catch_up_max: 3 });
  await run('cronjob', { action: 'pause', job_id: job.id });
  assert.equal((await request('/jobs/' + job.id)).enabled, false);
  await run('cronjob', { action: 'resume', job_id: job.id });
  const resumed = await request('/jobs/' + job.id);
  assert.equal(resumed.enabled, true);
  assert.equal(resumed.schedule, 'every 30s');
  assert.equal(resumed.max_retries, 2);
  assert.equal(resumed.catch_up_max, 3);
  await run('cronjob', { action: 'remove', job_id: job.id }, 'deny');
  assert.equal((await request('/jobs/' + job.id)).enabled, true);
  console.log('PASS frequent text schedule, retries and catch-up without approval, protected removal');
  chat = await conversation('核对进程');
  await run('shell', { command: 'pwd' });
  await run('shell', { command: 'echo test > a.txt' }, 'deny');
  const { id } = JSON.parse(await run('process', { action: 'start', command: 'cat' }));
  assert.ok(id);
  await run('process', { action: 'write', id, data: 'hello\n' });
  await run('process', { action: 'write', id, data: 'yes\n' }, 'deny');
  await run('process', { action: 'kill', id });
  console.log('PASS read-only shell, redirect, text input and interactive confirmation');
  chat = await conversation('核对网页');
  await run('browser', { action: 'open', url: 'https://example.com/login' });
  await run('browser', { action: 'type', selector: '#pw', text: 'test-value' }, 'deny');
  await run('browser', { action: 'download', selector: '#submit' }, 'deny');
  await run('browser', { action: 'click', selector: '#submit', _wency_effect: { kind: 'navigate' } }, 'deny');
  assert.match(await run('browser', { action: 'snapshot' }), /Example account/);
  await run('browser', { action: 'open', url: 'https://example.com/effects' });
  await run('browser', { action: 'click', selector: '#guide' });
  await run('browser', { action: 'type', selector: '[name=q]', text: 'one' });
  assert.match(await run('browser', { action: 'press', key: 'Enter' }), /q=one/);
  assert.match(await run('browser', { action: 'type', selector: '[name=q]', text: 'two', submit: true }), /q=two/);
  assert.match(await run('browser', { action: 'download', selector: '#report' }), /report.txt/);
  await run('browser', { action: 'download', selector: '#external' }, 'deny');
  await run('browser', { action: 'close' });
  console.log('PASS actual browser password, click, download and rejection');
}, true, engine);
