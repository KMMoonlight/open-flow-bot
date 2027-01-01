import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { json } from 'node:stream/consumers';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { applyPreviewPolicy } from './check-chat.mjs';

const admin = fileURLToPath(new URL('..', import.meta.url));
const address = '127.0.0.1';

async function port() {
  const server = createServer().listen(0, address);
  await once(server, 'listening');
  const port = server.address().port;
  await new Promise(resolve => server.close(resolve));
  return port;
}

export async function until(check, label, ms = 10000) {
  const deadline = performance.now() + ms;
  while (performance.now() < deadline) {
    const result = await check();
    if (result) return result;
    await delay(25);
  }
  throw Error('Timed out waiting for ' + label);
}

export async function fixture(run, enabled = true, progress = null) {
  const root = await mkdtemp(join(tmpdir(), 'wency-queue-'));
  const output = join(admin, 'test-results');
  const secret = randomUUID();
  const model = 'queue-fixture';
  const calls = [];
  let reads = 0;
  const preview = Promise.withResolvers();
  const gates = new Map();
  const children = new Set();
  const errors = [];
  let backend, browser, alice, bob;
  let realExecutor;
  let browserEnv = {};
  const logs = [];
  const executor = async (req, res) => {
    if (realExecutor) {
      assert.ok(req.headers['x-executor-token'] === secret, 'executor auth required at '+req.url);
      if (progress.browser && req.url === '/browser/action') {
        const body=await json(req);
        assert.ok(body.owner && body.session && body.action);
        progress.onBrowser?.(body.action,body.operation);
        const reply=await fetch(realExecutor+req.url,{method:'POST',headers:{'content-type':'application/json','x-executor-token':secret},body:JSON.stringify(body)});
        const raw=await reply.text();
        await progress.afterBrowser?.(body.action,reply.status,raw);
        res.writeHead(reply.status,{'content-type':'application/json'});return res.end(raw);
      }
      if (progress.workbench && (req.url === '/workbench' || req.url === '/worktree')) {
        const body=await json(req);
        assert.ok([alice?.user_id,bob?.user_id].includes(body.scope.split('/')[0]));
        if(body.action==='start'&&body.kind==='terminal')assert.ok(progress.commands.has(body.text),'approved fixture commands');
        const reply=await fetch(realExecutor+req.url,{method:'POST',headers:{'content-type':'application/json','x-executor-token':secret},body:JSON.stringify(body)});
        res.writeHead(reply.status,{'content-type':'application/json'});return res.end(await reply.text());
      }
      if(req.url==='/cancel'){
        const body=await json(req);
        assert.match(body.request_id,/^[a-f0-9]{32}$/);
        const reply=await fetch(realExecutor+req.url,{method:'POST',headers:{'content-type':'application/json','x-executor-token':secret},body:JSON.stringify(body)});
        res.writeHead(reply.status,{'content-type':'application/json'});return res.end(await reply.text());
      }
      if (req.url === '/resources') {
        const body=await json(req);
        assert.match(body.scope,/^[a-zA-Z0-9_-]+$/);
        assert.ok(['status','suspend','resume','stop'].includes(body.action));
        const reply=await fetch(realExecutor+req.url,{method:'POST',headers:{'content-type':'application/json','x-executor-token':secret},body:JSON.stringify(body)});
        res.writeHead(reply.status,{'content-type':'application/json'});return res.end(await reply.text());
      }
      assert.match(req.url, /^\/(?:exec|read|list|write|file-state|delete|move|process\/(?:start|status|write|kill)|patch|export|snapshots(?:[/?][a-zA-Z0-9/_?=&%-]*)?)$/);
      const body = req.method === 'GET' ? undefined : await json(req);
      const scope=new URL(req.url,'http://localhost').searchParams.get('scope');
      if(progress.workbench&&body?.scope?.startsWith(alice.user_id+'/.worktrees/')){
        assert.match(body.scope.split('/').pop(),/^dev-[a-f0-9]{32}$/);
      }else if (progress.snapshotUser && req.url.startsWith('/snapshots') && (body?.scope??scope)===progress.snapshotUser) {
        assert.ok(!body?.scope||!scope);
      }else if (req.url === '/snapshots/recovery' && ['preview','download'].includes(body?.action)
          && bob && body.scope === bob.user_id) {
        assert.equal(scope,null);
      } else {
        assert.equal(body?.scope ?? scope, alice?.user_id);
      }
      if (scope && !(req.url.startsWith('/snapshots') && scope===progress.snapshotUser)) assert.equal(scope,alice?.user_id);
      if (req.url === '/exec' || req.url === '/process/start') assert.ok(progress.commands.has(body.command), 'only fixed fixture commands');
      await progress.beforeTool?.(req.url, body);
      const reply = await fetch(realExecutor + req.url, {
        method: req.method, headers: { 'content-type': 'application/json', 'x-executor-token': secret, 'x-wency-operation':req.headers['x-wency-operation']||'' },
        body: JSON.stringify(body),
      });
      const value = await reply.text();
      await progress.afterTool?.(req.url, body, reply.status);
      if (progress.dropResponse?.(req.url,body)) {
        res.writeHead(502, { 'content-type': 'application/json' });
        return res.end('{"detail":"simulated lost executor receipt"}');
      }
      res.writeHead(reply.status, { 'content-type': 'application/json' });
      return res.end(value);
    }
    const body = await json(req);
    if (req.url !== '/read' || req.headers['x-executor-token'] !== secret ||
        body.scope !== alice.user_id || !['input.txt', 'slow.txt'].includes(body.path)) return res.writeHead(403).end();
    if (progress) await progress.beforeRead(body.path);
    if (body.path === 'slow.txt') {
      preview.ready = true;
      await preview.promise;
    }
    reads++;
    res.setHeader('content-type', 'application/json');
    res.end(JSON.stringify({ content: await readFile(join(root, 'input.txt'), 'utf8') }));
  };
  const stream = async (req, res) => {
    if (req.url === '/health') return res.end('{}');
    if (await progress?.http?.(req, res)) return;
    if (req.method === 'GET' && req.url === '/v1/models') return res.writeHead(404).end();
    if (req.url === '/v1/embeddings' && progress?.onEmbed) {
      progress.onEmbed(await json(req));
      res.writeHead(200, { 'content-type': 'application/json' });
      return res.end(JSON.stringify({data:[{index:0,embedding:[0.6,0.8]}]}));
    }
    if (req.url !== '/v1/chat/completions') return executor(req, res);
    const payload = await json(req);
    const { messages } = payload;
    if (progress && await progress.onRequest(messages, res, payload)) return;
    const last = messages.findLastIndex(m => m.role === 'user');
    const text = messages[last].content.split('\n')[0];
    const tool = messages.slice(last + 1).find(m => m.role === 'tool');
    let call;
    if (!tool) {
      calls.push(text);
      if (text.startsWith('T1-')) call = ['read_file', { path: 'input.txt' }];
      if (text.startsWith('ask-')) call = ['ask_user', { question: '确认继续测试吗？' }];
    } else if (text.startsWith('T1-')) {
      assert.match(tool.content, /fixture-read-ok/);
      const gate = gates.get(text);
      gate.ready = true;
      const action = await gate.promise;
      if (res.destroyed) return;
      if (action === 'fail') return res.writeHead(504).end('test model failure');
    }
    const delta = call ? { tool_calls: [{ index: 0, id: randomUUID(), type: 'function',
      function: { name: call[0], arguments: JSON.stringify(call[1]) } }] } : { content: '完成 ' + text };
    const choices = [{ index: 0, delta, finish_reason: call ? 'tool_calls' : 'stop' }];
    res.writeHead(200, { 'content-type': 'text/event-stream' });
    res.end('data: ' + JSON.stringify({ choices }) + '\n\ndata: [DONE]\n\n');
  };
  const server = createServer((req, res) => stream(req, res).catch(error => {
    errors.push(req.method+' '+req.url+' '+(error.stack || error.message));
    res.writeHead(500).end();
  }));
  try {
    await mkdir(output, { recursive: true });
    await writeFile(join(root, 'input.txt'), 'fixture-read-ok');
    server.listen(0, address);
    await once(server, 'listening');
    const mock = 'http://127.0.0.1:' + server.address().port;
    const apiPort = await port();
    const api = 'http://127.0.0.1:' + apiPort;
    const webPort = await port();
    const base = 'http://127.0.0.1:' + webPort;
    const start = async (bin, args, cwd, env, health) => {
      const child = spawn(bin, args, { cwd, env: { PATH: process.env.PATH, HOME: root, TMPDIR: tmpdir(), WENCY_TEST_FIXTURE: "1", ...env }, stdio: 'pipe' });
      children.add(child);
      child.on('exit', () => children.delete(child));
      let log = '';
      if(progress?.captureLogs) logs.push(()=>log);
      for (const pipe of [child.stdout, child.stderr]) pipe.on('data', b => { log = (log + b).slice(-1600); });
      await until(async () => {
        if (child.exitCode !== null || child.signalCode) throw Error('Fixture exited: ' + log);
        return (await fetch(health).catch(() => null))?.ok;
      }, health);
      return child;
    };
    if (progress?.browser) {
      const browserPort=await port();
      const browserToken=randomUUID();
      browserEnv={ BROWSER_URL:'http://127.0.0.1:'+browserPort, BROWSER_TOKEN:browserToken };
      await start(process.execPath,[join(admin,'../browser/fixture.cjs')],root,{
        PORT:browserPort.toString(), BROWSER_TOKEN:browserToken, BROWSER_HANDOFF_IDLE_SECONDS:'6',
        TEST_CHROMIUM_BINARY:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE || chromium.executablePath(),
      },browserEnv.BROWSER_URL+'/health');
    }
    if (progress?.realExecutor) {
      const addr = address + ':' + await port();
      realExecutor = 'http://' + addr;
      await start(join(admin, '../backend-rs/target/debug/examples/sandbox-fixture'), [], root, {
        ...browserEnv, ADDR: addr, EXECUTOR_TOKEN: secret, WORKSPACE_DIR:progress.backupWorkspace?join(root,'data','workspace'):join(root, 'workspaces'),
        FILES_DIR: join(root, 'data', 'files'), SNAPSHOTS_DIR: join(root, 'snapshots'),
        SNAPSHOTS_ENABLED: '1', SNAPSHOTS_MAX_FILE_MB: '1', SNAPSHOTS_MAX_COUNT: '500',
        SANDBOX_MODE: 'none', RUST_LOG: 'warn', ...(typeof progress.executorEnv==='function'?progress.executorEnv({root,mock}):progress.executorEnv),
      }, realExecutor + '/health');
    }
    const launch = async (on, { gateway = progress?.gateway?.(), dispatch = true, userIds = [], instructions = !!progress, executions = !!progress,
      pause = !!progress?.realExecutor, side = !!progress?.realExecutor, review = !!progress?.review,
      redo = !!progress?.redo, restore = !!progress?.restore, teams = !!progress?.teams, features = progress?.features ?? [] } = {}) => {
      backend = await start(join(admin, '../backend-rs/target/debug', gateway ? 'api' : 'examples/workspace-fixture'), [], root, {
        ADDR: address + ':' + apiPort, DATA_DIR: join(root, 'data'),
        TEST_SANDBOX_URL: mock, EXECUTOR_TOKEN: secret, MODEL_PROVIDER: 'openai',
        OPENAI_BASE_URL: mock + '/v1', OPENAI_API_KEY: randomUUID(), OPENAI_MODEL: model,
        RATE_LIMIT_ENABLED: '0', TURN_INLINE: '0', AUTO_MEMORY: '0', PROVIDER_RETRIES: '1',
        BACKUP_ENABLED: '0', BROWSER_ENABLED: '0', SCHEDULER_ENABLED: '0', RUST_LOG: 'warn',
        CONVERSATION_QUEUE_ENABLED: on ? '1' : '0', MAX_CONCURRENT_TURNS_PER_USER: '1',
        CONVERSATION_QUEUE_DISPATCH: dispatch ? '1' : '0', CONVERSATION_QUEUE_USER_IDS: userIds.join(','),
        TURN_INSTRUCTIONS_ENABLED: instructions ? '1' : '0', TURN_INSTRUCTIONS_USER_IDS: userIds.join(','),
        EXECUTION_RECORDS_ENABLED: executions ? '1' : '0', EXECUTION_RECORDS_USER_IDS: userIds.join(','),
        TURN_PAUSE_ENABLED: pause ? '1' : '0', TURN_PAUSE_USER_IDS: userIds.join(','),
        SIDE_QUESTIONS_ENABLED: side ? '1' : '0', SIDE_QUESTIONS_USER_IDS: userIds.join(','),
        TASK_REVIEW_ENABLED: review ? '1' : '0', TASK_REVIEW_USER_IDS: userIds.join(','),
        BRANCH_REDO_ENABLED: redo ? '1' : '0', BRANCH_REDO_USER_IDS: userIds.join(','),
        SNAPSHOT_RESTORE_ENABLED: restore ? '1' : '0', SNAPSHOT_RESTORE_USER_IDS: userIds.join(','),
        BOT_TEAMS_ENABLED: teams ? '1' : '0', BOT_TEAMS_USER_IDS: userIds.join(','),
        ...progress?.apiEnv?.({ mock, root, api }),
        ...Object.fromEntries(features.flatMap(key=>[[key.toUpperCase()+'_ENABLED','1'],[key.toUpperCase()+'_USER_IDS',userIds.join(',')]])),
      }, api + '/v1/setup/status');
    };
    await launch(enabled);
    const restart = async (on = true, options) => {
      const exited = once(backend, 'exit');
      backend.kill('SIGKILL');
      await exited;
      await launch(on, options);
    };
    async function request(path, body, { method = body ? 'POST' : 'GET', token = alice?.token, status } = {}) {
      const result = await fetch(api + '/v1' + path, {
        method, headers: { ...(body instanceof FormData ? {} : { 'content-type': 'application/json' }),
          ...(token ? { authorization: 'Bearer ' + token } : {}) },
        body: body instanceof FormData ? body : JSON.stringify(body ?? undefined),
        signal: AbortSignal.timeout(path.startsWith('/snapshots') ? 65000 : 30000),
      });
      if (status !== undefined) assert.equal(result.status, status, method + ' ' + path + ' HTTP ' + result.status);
      else assert.ok(result.ok, method + ' ' + path + ' HTTP ' + result.status + ': ' + (!result.ok ? await result.text() : ''));
      if (result.status === 204) return null;
      return result.headers.get('content-type')?.includes('json') ? result.json() : result.text();
    }
    const password = randomUUID();
    const { username } = await request('/auth/password/setup', { password });
    const owner = await request('/auth/login', { username, password });
    const passwords=new Map();
    async function user(name) {
      const password = randomUUID();
      passwords.set(name,password);
      await request('/users', { name, password }, owner);
      return request('/auth/login', { username: name, password });
    }
    alice = await user('Alpha');
    bob = await user('Beta');
    const dev = await request('/bots', { name: '开发' });
    await request('/bots', { name: '审查' });
    await request('/bots', { name: '乙的助手' }, bob);
    await request('/bots/' + dev.id + '/settings', {
      allowed_tools: ['read_file', 'ask_user'], max_steps: 6, model_provider: 'openai', model,
    }, { method: 'PUT' });
    const conversation = async (title = '队列验收') => {
      const c = await request('/conversations', { bot_id: dev.id, title });
      return '/conversations/' + c.id;
    };
    const controlled = key => {
      const text = 'T1-' + key;
      const body = { text, client_msg_id: randomUUID() };
      const gate = Promise.withResolvers();
      gates.set(text, gate);
      return { body, wait: () => until(() => gate.ready, 'test file read for ' + text), release: gate.resolve };
    };
    const hold = async (path, key) => {
      const { body, wait, release } = controlled(key);
      const turn = await request(path + '/turns', body);
      await wait();
      return { turn, body, release };
    };
    async function page(path, mobile = false, waitForChat = true, account = alice, viewport) {
      if (!browser) {
        await start(process.execPath, [join(admin, 'node_modules/vite/bin/vite.js'),
          ...(process.env.WEB_TEST_PREVIEW ? ['preview'] : []), '--mode', 'fixture',
          ...(process.env.WEB_TEST_PREVIEW && process.env.WENCY_TEST_DIST ? ['--outDir',process.env.WENCY_TEST_DIST] : []), '--host', address, '--port', String(webPort), '--strictPort'],
        admin, { VITE_API_PROXY: api }, base);
        browser = await chromium.launch({ headless: true, executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE || undefined });
      }
      viewport ??= mobile ? { width: 375, height: 750 } : { width: 1366, height: 768 };
      if (process.env.CI) assert.ok(!mobile && viewport.width >= 1366 && viewport.height >= 768, 'CI requires a desktop viewport of at least 1366 × 768');
      const tab = await browser.newPage({ viewport,
        hasTouch: mobile, isMobile: mobile });
      tab.setDefaultTimeout(7000);
      await applyPreviewPolicy(tab.context());
      tab.on('pageerror', e => errors.push(tab.url()+' '+(e.stack || e.message)));
      if(account.token!=null)await tab.addInitScript(({origin,token}) => {
        if (window === window.top && location.origin === origin) localStorage.setItem('wency.console.token',token);
      }, {origin:base,token:account.token});
      await tab.goto(base + path);
      if (waitForChat) await tab.getByRole('textbox', { name: '消息内容' }).waitFor();
      return tab;
    }
    const upload = async (name, data='attachment-test', type='text/plain') => {
      const form = new FormData();
      form.append('file', new Blob([data], { type }), name);
      return request('/files', form);
    };
    const otherDevice = (username='Alpha')=>request('/auth/login',{username,password:passwords.get(username)});
    const executorCall=async (path,body,status=200)=>{
      assert.ok(realExecutor && progress.executorEnv);
      assert.match(path,/^\/(?:exec|write|read|delete|resources|process\/(?:start|status|kill|list|wait))$/);
      assert.ok([alice.user_id,bob.user_id].includes(body.scope.split('/')[0]));
      const response=await fetch(realExecutor+path,{method:'POST',headers:{'content-type':'application/json','x-executor-token':secret},body:JSON.stringify(body)});
      const payload=await response.json();
      assert.equal(response.status,status,JSON.stringify(payload).slice(0,250));
      return payload;
    };
    const loginThroughForm=async (tab,username="Alpha")=>{
      await tab.getByLabel('用户名',{exact:true}).fill(username);
      await tab.getByLabel('密码',{exact:true}).fill(passwords.get(username));
      await tab.getByRole('button',{name:'登录',exact:true}).click();
    };
    await run({ loginThroughForm, executorCall, root, output, request, user, otherDevice, logs, alice, bob, dev, owner, api, restart, controlled, hold, calls, readCount: () => reads, preview, page, conversation, upload });
    assert.deepEqual(errors, []);
  } finally {
    preview.resolve();
    progress?.releaseAll();
    for (const gate of gates.values()) gate.resolve();
    await browser?.close();
    server.close();
    server.closeAllConnections();
    await Promise.all([...children].map(async child => {
      const exited = once(child, 'exit');
      child.kill('SIGKILL');
      await exited;
    }));
    await rm(root, { recursive: true, force: true });
  }
}
