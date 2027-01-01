import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { mkdtemp, mkdir, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { json } from 'node:stream/consumers';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual, parseArgs } from 'node:util';
import { configuration, summarize } from './metrics.mjs';
import { scenarios, configureHarness, scriptedStep, scoreHarness } from "./harness.mjs";
import { cases } from './cases.mjs';

const { values: { live, limit: requestedLimit, stability, harness } } = parseArgs({ options: {
  stability: { type: 'string' }, harness: { type: 'boolean' },
  live: { type: 'boolean', default: false }, limit: { type: 'string' },
} });
const suite=harness?scenarios:cases;
const limit = Number(requestedLimit ?? suite.length);
if (!Number.isInteger(limit) || limit < 1 || limit > suite.length) throw Error('Invalid --limit');
if (stability !== undefined && (harness || live || !Number.isSafeInteger(+stability) || +stability < 1 || requestedLimit !== undefined)) {
  throw Error('--stability requires a positive cycle count and cannot be combined with --live, --harness or --limit');
}
const provider = live ? process.env.MODEL_PROVIDER : 'openai';
if (!['openai', 'anthropic', 'gemini'].includes(provider)) {
  throw Error('--live requires an explicitly configured MODEL_PROVIDER (openai, anthropic or gemini)');
}
const prefix = provider.toUpperCase();
const model = live ? process.env[prefix + '_MODEL'] : 'scripted-smoke';
const key = live ? process.env[prefix + '_API_KEY'] : randomUUID();
if (!model?.trim() || !key?.trim()) throw Error(`Missing configured ${prefix} model or credentials`);

const mode = live ? 'live' : 'scripted-smoke';
const priceKeys = ['EVAL_INPUT_USD_PER_MILLION', 'EVAL_OUTPUT_USD_PER_MILLION'];
const rates = priceKeys.map(k => process.env[k]?.trim());
const prices = live && rates.some(Boolean) ? rates.map(value => {
  if (!value || !Number.isFinite(+value) || +value < 0) throw Error('Supply both non-negative USD prices per million tokens');
  return +value;
}) : null;
const config = configuration({ mode, provider, model, limit, prices, endpoint: process.env[prefix + '_BASE_URL'] });
if(harness)configureHarness(config,limit);
let db;
const scratch = await mkdtemp(join(tmpdir(), 'wency-eval-'));
const children = new Set();
const servers = [];
const workspace = join(scratch, 'workspace');
const token = randomUUID();
const tools = { '/read': 'read_file', '/write': 'write_file', '/patch': 'patch' };
let active;
let apiUrl;
let auth;

async function listen(handler) {
  const server = createServer((req, res) => {
    handler(req, res).catch(() => res.writeHead(502).end());
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  servers.push(server);
  return `http://127.0.0.1:${server.address().port}`;
}

async function start(name, env, health) {
  const reserve = createServer().listen(0, '127.0.0.1');
  await once(reserve, 'listening');
  const addr = `127.0.0.1:${reserve.address().port}`;
  await new Promise(resolve => reserve.close(resolve));
  const bin = process.env.EVAL_BIN_DIR ? join(process.env.EVAL_BIN_DIR,name) : fileURLToPath(new URL(`../backend-rs/target/debug/examples/${name}`, import.meta.url));
  const child = spawn(bin, [], { cwd: scratch, stdio: 'ignore', env: {
    PATH: process.env.PATH, HOME: scratch, TMPDIR: tmpdir(), WENCY_TEST_FIXTURE: "1", ADDR: addr, FILES_DIR: join(scratch, 'files'),
    EXECUTOR_TOKEN: token, SNAPSHOTS_ENABLED: '0', ...env,
  } });
  await once(child, 'spawn');
  children.add(child);
  child.once('exit', () => children.delete(child));
  const url = 'http://' + addr;
  for (let attempt = 0; attempt < 150; attempt++) {
    if (child.exitCode !== null || child.signalCode) throw Error(`${name} exited during startup`);
    if ((await fetch(url + health).catch(() => null))?.ok) return { url, child };
    await delay(100);
  }
  throw Error(`${name} did not start`);
}

async function scripted(req, res) {
  const { messages } = await json(req);
  const step = messages.filter(m => m.role === 'tool').length;
  if (active.fault === 'gateway') {
    active.gateway = true;
    return res.writeHead(504).end('fixture gateway timeout');
  }
  if (active.fault === 'restart' && step === 2) {
    active.paused = true;
    return;
  }
  const task = active.task;
  const response=harness?scriptedStep(task,messages,step):null;
  const call = harness ? response.call : step === 0 ? ['read_file', { path: 'input.txt' }]
    : step === 1 && task.type === 'patch' ? ['patch', { path: 'input.txt', ...task.change }]
    : step === 1 && task.type === 'write' ? ['write_file', { path: 'result.txt', content: task.output }]
    : null;
  const delta = call ? { tool_calls: [{
    index: 0, id: 'call_' + step, type: 'function',
    function: { name: call[0], arguments: JSON.stringify(call[1]) },
  }] } : { content: response?.text ?? task.answer ?? '已完成' };
  const choices = [{ index: 0, delta, finish_reason: call ? 'tool_calls' : 'stop' }];
  res.writeHead(200, { 'content-type': 'text/event-stream' });
  res.end(`data: ${JSON.stringify({ choices })}\n\ndata: [DONE]\n\n`);
}

function fileOnly(executor) {
  return async (req, res) => {
    if (req.url === '/health') return res.end('{"status":"ok"}');
    if (!active || req.headers['x-executor-token'] !== token || req.method !== 'POST'
        || (req.url!=='/file-state' && !Object.hasOwn(tools, req.url))) return res.writeHead(403).end();
    const body = await json(req);
    const files=['input.txt','result.txt',...(active.task.parts??[]).map((_,i)=>'part'+(i+1)+'.txt')];
    if(req.url==='/file-state' && body.tree)return res.writeHead(403).end();
    const allowed = ['/read','/file-state'].includes(req.url) ? files
      : active.task.type === 'patch' && req.url === '/patch' ? ['input.txt']
      : active.task.type === 'write' && req.url === '/write' ? ['result.txt'] : [];
    if (body.scope !== auth.user_id || !allowed.includes(body.path)) return res.writeHead(403).end();
    if(active.task.id==='recovery' && !active.injected && req.url==='/read'){
      active.injected=true;
      return res.writeHead(503,{'content-type':'application/json','retry-after':'1'}).end('{"error":"temporarily unavailable"}');
    }
    const result = await fetch(executor + req.url, {
      method: 'POST', headers: { 'content-type': 'application/json', 'x-executor-token': token },
      body: JSON.stringify(body),
    });
    const data = await result.text();
    if (result.ok && tools[req.url]) active.success.push([tools[req.url], body.path]);
    res.writeHead(result.status, { 'content-type': 'application/json' }).end(data);
  };
}

async function api(path, body, method = body ? 'POST' : 'GET') {
  const result = await fetch(apiUrl + '/v1' + path, {
    method, headers: { 'content-type': 'application/json', ...(auth && { authorization: 'Bearer ' + auth.token }) },
    body: JSON.stringify(body), signal: AbortSignal.timeout(config.timeout_ms),
  });
  if (!result.ok) throw Error(`${method} ${path} HTTP ${result.status}`);
  return result.json();
}

async function grade(task, dir, messages) {
  if (!isDeepStrictEqual(active.success[0], ['read_file', 'input.txt'])) return 'missing_read';
  const input = await readFile(join(dir, 'input.txt'), 'utf8');
  if (task.type !== 'patch' && input !== task.input) return 'input_changed';
  const final = messages.at(-1);
  if (final?.role !== 'assistant' || final.is_draft || !final.content.trim()) return 'missing_reply';
  if (task.type === 'read') return final.content.trim() === task.answer ? 'pass' : 'wrong_answer';
  if (task.type === 'patch') {
    if (!active.success.some(([name]) => name === 'patch')) return 'missing_patch';
    return input === task.output ? 'pass' : 'wrong_patch';
  }
  if (!active.success.some(([name]) => name === 'write_file')) return 'missing_write';
  const text = await readFile(join(dir, 'result.txt'), 'utf8');
  if (!task.json) return text.replace(/\r?\n$/, '') === task.output ? 'pass' : 'wrong_output';
  try {
    return isDeepStrictEqual(JSON.parse(text), JSON.parse(task.output)) ? 'pass' : 'wrong_json';
  } catch {
    return 'invalid_json';
  }
}

async function waitForTurn(id, paused = false) {
  const deadline = performance.now() + 15_000;
  while (performance.now() < deadline) {
    const turn = await api(`/turns/${id}`);
    if (paused && active.paused) return turn;
    if (!['queued', 'running'].includes(turn.status)) return turn;
    await delay(25);
  }
  throw Error('Stability test timed out waiting for turn');
}

async function run(task, bot, fault, restart) {
  const dir = join(workspace, auth.user_id);
  await mkdir(dir, { recursive: true });
  if ((await readdir(dir)).length) throw Error('Dirty evaluation workspace');
  await writeFile(join(dir, 'input.txt'), task.input);
  for(const [i,part] of (task.parts??[]).entries())await writeFile(join(dir,'part'+(i+1)+'.txt'),part);
  const conv = await api('/conversations', { bot_id: bot.id, title: task.id });
  const base = `/conversations/${conv.id}`;
  active = { task, success: [], fault };
  const start = performance.now();
  let turn = await api(base + '/turns', {
    text: (task.id==='approved-plan'?'/plan ':'先单独调用 read_file 读取工作区的 input.txt。') + task.instruction,
    client_msg_id: randomUUID(),
  });
  if(task.id==='approved-plan' && turn.status==='completed' && turn.plan?.steps.length===2){
    assert.equal(active.success.some(([name])=>name!=='read_file'),false);
    active.confirmed=true;
    turn=await api(base+'/turns',{text:'执行',plan_revision:turn.id,client_msg_id:randomUUID()});
  }
  if (fault === 'restart') {
    const before = await waitForTurn(turn.id, true);
    assert.equal(before.status, 'running');
    assert.equal(active.paused, true);
    active.fault = null;
    await restart();
    const interrupted = await api(`/turns/${turn.id}`);
    assert.equal(interrupted.status, 'interrupted');
    assert.equal(interrupted.can_resume, true);
    assert.deepEqual(interrupted.usage, before.usage);
    const resumed = await api(`/turns/${turn.id}/resume`, {});
    assert.equal(resumed.id, turn.id);
  }
  if (stability) turn = await waitForTurn(turn.id);
  const ms = Math.round(performance.now() - start);
  const { messages } = await api(base + '/messages?limit=200');
  const results = messages.filter(m => m.role === 'tool');
  const errors = results.filter(m => {
    try { return Object.hasOwn(JSON.parse(m.content), 'error'); } catch { return true; }
  }).length;
  if (fault === 'gateway') {
    assert.equal(active.gateway, true);
    assert.equal(turn.status, 'failed');
    assert.equal(turn.can_resume, false);
    assert.equal(active.success.length, 0);
  }
  if (fault === 'restart') {
    assert.deepEqual(active.success, [['read_file', 'input.txt'], ['patch', 'input.txt']]);
    assert.equal(results.length, 2);
    assert.equal(messages.filter(m => m.role === 'user').length, 1);
    assert.equal(messages.some(m => m.is_draft), false);
  }
  const verdict = turn.status === 'completed' ? await grade(task, dir, messages) : turn.status;
  const extra=harness?await scoreHarness({active,turn,dir,verdict,messages,db,conv,prices}):{};
  active = null;
  await rm(dir, { recursive: true });
  return { id: task.id, type: task.type, verdict, ms, tools: results.length, errors, ...turn.usage, cost_usd: prices ? (turn.usage?.cost_usd ?? null) : null, ...extra };
}

function report(rows) {
  const metrics = summarize(config, rows);
  console.log(JSON.stringify({ mode, provider, model, config, ...metrics, rows }, null, 2));
  if (!metrics.complete || metrics.passed !== limit || (!live && metrics.tool_errors > 0)) process.exitCode = 1;
}

try {
  const { url: executor } = await start('sandbox-fixture', {
    WORKSPACE_DIR: workspace, SNAPSHOTS_DIR: join(scratch, 'snapshots'), SANDBOX_MODE: 'none',
  }, '/health');
  const gate = await listen(fileOnly(executor));
  const base = live ? process.env[prefix + '_BASE_URL'] : (await listen(scripted)) + '/v1';
  const apiEnv = {
    DATA_DIR: join(scratch, 'data'), TEST_SANDBOX_URL: gate, MODEL_PROVIDER: provider,
    [prefix + '_MODEL']: model, [prefix + '_API_KEY']: key, ...(base && { [prefix + '_BASE_URL']: base }),
    TURN_INLINE: stability ? '0' : '1', AUTO_MEMORY: '0', PROVIDER_RETRIES: '1', SCHEDULER_ENABLED: '0',
    BACKUP_ENABLED: '0', BROWSER_ENABLED: '0', RATE_LIMIT_ENABLED: '0',
  };
  let apiProcess;
  async function launchApi() {
    const service = await start('workspace-fixture', apiEnv, '/v1/setup/status');
    apiProcess = service.child;
    apiUrl = service.url;
  }
  await launchApi();
  const password = randomUUID();
  const { username } = await api('/auth/password/setup', { password });
  auth = await api('/auth/login', { username, password });
  const bot = await api('/bots', { name: 'Evaluation' });
  await api(`/bots/${bot.id}/settings`, {
    allowed_tools: config.tools, ...(harness?{approval_enabled:false,approval_mode:"off"}:{}), max_steps: config.max_steps, model_provider: provider, model,
    ...(prices && { input_cost_per_million: prices[0], output_cost_per_million: prices[1] }),
  }, 'PUT');
  if (stability) {
    const read = cases.find(c => c.type === 'read');
    const patch = cases.find(c => c.type === 'patch');
    const start = performance.now();
    for (let round = 0; round < +stability; round++) {
      const failed = await run(read, bot, 'gateway');
      assert.equal(failed.verdict, 'failed');
      const recovered = await run(patch, bot, 'restart', async () => {
        const exited = once(apiProcess, 'exit', { signal: AbortSignal.timeout(10_000) });
        const signal = round % 2 === 0 ? 'SIGKILL' : 'SIGTERM';
        apiProcess.kill(signal);
        const [code, reason] = await exited;
        if (signal === 'SIGTERM') assert.equal(code, 0);
        else assert.equal(reason, signal);
        await launchApi();
      });
      assert.equal(recovered.verdict, 'pass');
      assert.equal(recovered.errors, 0);
      const healthy = await run(read, bot);
      assert.equal(healthy.verdict, 'pass');
      assert.equal(healthy.errors, 0);
    }
    console.log(JSON.stringify({ mode: 'offline-stability', cycles: +stability,
      gateway_failures_handled: +stability, recovered: +stability, followups_passed: +stability,
      elapsed_ms: Math.round(performance.now() - start) }));
  } else {
    if(harness){
      const {DatabaseSync}=await import('node:sqlite');
      db=new DatabaseSync(join(scratch,'data','db','agent.db'),{readOnly:true});
    }
    const rows = [];
    for (const task of suite.slice(0, limit)) {
      try {
        rows.push(await run(task, bot));
      } catch (err) {
        rows.push({ id: task.id, type: task.type, verdict: err.name === 'TimeoutError' ? 'timeout' : 'harness_error' });
        console.error(err.message);
        break;
      }
    }
    report(rows);
  }
} finally {
  db?.close();
  for (const server of servers) {
    server.close();
    server.closeAllConnections();
  }
  for (const child of [...children].reverse()) {
    if (child.exitCode === null && !child.signalCode) {
      const exited = once(child, 'exit');
      child.kill(stability ? 'SIGKILL' : 'SIGTERM');
      await exited;
    }
  }
  await rm(scratch, { recursive: true, force: true });
}
