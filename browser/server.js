'use strict';

const http = require('http');
const crypto = require('crypto');
const dns = require('dns').promises;
const net = require('net');
const fs = require('fs').promises;
const { chromium } = require('playwright');
const { inspectEffect } = require('./effects');

const PORT = Number(process.env.PORT || 8091);
const desktop = process.env.WENCY_DESKTOP_BROWSER === '1';
const TOKEN = desktop ? crypto.randomBytes(32).toString('hex') : process.env.BROWSER_TOKEN || '';
const MAX_SESSIONS = Math.max(1, Number(process.env.BROWSER_MAX_SESSIONS || 8));
const IDLE_MS = Math.max(60_000, Number(process.env.BROWSER_IDLE_MS || 30 * 60 * 1000));
const ACTION_TIMEOUT_MS = Math.max(1_000, Number(process.env.BROWSER_ACTION_TIMEOUT_MS || 30_000));
const NAV_TIMEOUT_MS = Math.max(1_000, Number(process.env.BROWSER_NAV_TIMEOUT_MS || 30_000));
const MAX_BODY_BYTES = Math.max(1_024, Number(process.env.BROWSER_MAX_BODY_BYTES || 2 * 1024 * 1024));
const MAX_TEXT_CHARS = Math.max(1_000, Number(process.env.BROWSER_MAX_TEXT_CHARS || 20_000));
const MAX_HTML_CHARS = Math.max(1_000, Number(process.env.BROWSER_MAX_HTML_CHARS || 50_000));
const MAX_SCREENSHOT_BYTES = Math.max(
  1_024,
  Number(process.env.BROWSER_MAX_SCREENSHOT_BYTES || 8 * 1024 * 1024),
);
const VIEWPORT = {
  width: Math.max(320, Number(process.env.BROWSER_VIEWPORT_WIDTH || 1280)),
  height: Math.max(240, Number(process.env.BROWSER_VIEWPORT_HEIGHT || 800)),
};
const MAX_EXEC_CODE_CHARS = Math.max(1_000, Number(process.env.BROWSER_MAX_EXEC_CHARS || 50_000));
const MAX_CDP_RESULT_CHARS = Math.max(
  1_000,
  Number(process.env.BROWSER_MAX_CDP_RESULT_CHARS || 200_000),
);

const BROWSER_PROVIDER = (process.env.BROWSER_PROVIDER || 'local').trim().toLowerCase();
const BROWSER_CDP_URL = (process.env.BROWSER_CDP_URL || '').trim();
const BROWSERBASE_API_KEY = (process.env.BROWSERBASE_API_KEY || '').trim();
const BROWSERBASE_PROJECT_ID = (process.env.BROWSERBASE_PROJECT_ID || '').trim();
const BROWSERBASE_BASE_URL = (
  process.env.BROWSERBASE_BASE_URL || 'https://api.browserbase.com'
)
  .trim()
  .replace(/\/+$/, '');
const BROWSERBASE_TIMEOUT_MS = Math.max(
  5_000,
  Number(process.env.BROWSERBASE_TIMEOUT_MS || 30_000),
);

const CDP_METHODS = new Set([
  'Runtime.evaluate',
  'Runtime.getProperties',
  'Runtime.compileScript',
  'DOM.getDocument',
  'DOM.querySelector',
  'DOM.querySelectorAll',
  'DOM.getOuterHTML',
  'DOM.describeNode',
  'DOM.getBoxModel',
  'Page.captureScreenshot',
  'Page.getLayoutMetrics',
  'Page.getNavigationHistory',
  'Page.getFrameTree',
  'Emulation.setDeviceMetricsOverride',
  'Emulation.clearDeviceMetricsOverride',
  'Emulation.setEmulatedMedia',
  'Input.dispatchMouseEvent',
  'Input.dispatchKeyEvent',
  'Input.insertText',
  'Log.enable',
  'Log.clear',
  'Performance.getMetrics',
  'Performance.enable',
  'Accessibility.getFullAXTree',
  'CSS.getComputedStyleForNode',
]);

class HttpError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

const badRequest = (message) => new HttpError(400, message);
const notFound = (message) => new HttpError(404, message);

let browser = null;
let remoteSessionId = null;
const sessions = new Map();
const handoff = require('./handoff');
const dnsCache = new Map();
const DNS_CACHE_MS = 60_000;

let egressProxy = null;
let egressProxyPort = 0;

async function resolvePublic(hostname) {
  const host = String(hostname || '')
    .replace(/^\[|\]$/g, '')
    .toLowerCase()
    .replace(/\.$/, '');
  if (
    !host ||
    host === 'localhost' ||
    host.endsWith('.localhost') ||
    host === 'metadata.google.internal'
  ) {
    throw new Error('private, loopback and link-local hosts are blocked');
  }
  if (net.isIP(host)) {
    if (isPrivateIp(host)) {
      throw new Error('private, loopback and link-local hosts are blocked');
    }
    return [{ address: host, family: net.isIP(host) }];
  }
  let records;
  try {
    records = await dns.lookup(host, { all: true, verbatim: true });
  } catch {
    throw new Error('hostname could not be resolved');
  }
  if (!records.length || records.some((record) => isPrivateIp(record.address))) {
    throw new Error('private, loopback and link-local hosts are blocked');
  }
  return records;
}

function connectAny(records, port) {
  return new Promise((resolve, reject) => {
    let index = 0;
    const attempt = () => {
      const record = records[index++];
      if (!record) {
        reject(new Error('connection failed'));
        return;
      }
      const socket = net.connect({ host: record.address, port });
      socket.setTimeout(15_000, () => socket.destroy(new Error('connect timeout')));
      const fail = (error) => {
        socket.destroy();
        if (index < records.length) {
          attempt();
        } else {
          reject(error);
        }
      };
      socket.once('error', fail);
      socket.once('connect', () => {
        socket.removeListener('error', fail);
        socket.setTimeout(0);
        socket.on('error', () => {});
        resolve(socket);
      });
    };
    attempt();
  });
}

function parseAuthority(value, fallbackPort) {
  const raw = String(value || '');
  if (raw.startsWith('[')) {
    const end = raw.indexOf(']');
    if (end < 0) throw new Error('invalid authority');
    const host = raw.slice(1, end);
    const rest = raw.slice(end + 1);
    const port = rest.startsWith(':') ? Number(rest.slice(1)) : fallbackPort;
    return { host, port };
  }
  const index = raw.lastIndexOf(':');
  if (index > -1 && /^\d+$/.test(raw.slice(index + 1))) {
    return { host: raw.slice(0, index), port: Number(raw.slice(index + 1)) };
  }
  return { host: raw, port: fallbackPort };
}

async function handleConnect(req, clientSocket, head) {
  let target;
  try {
    const { host, port } = parseAuthority(req.url, 443);
    if (!Number.isInteger(port) || port < 1 || port > 65_535) throw new Error('invalid port');
    const records = await resolvePublic(host);
    target = await connectAny(records, port);
  } catch {
    clientSocket.end('HTTP/1.1 403 Forbidden\r\n\r\n');
    return;
  }
  clientSocket.write('HTTP/1.1 200 Connection Established\r\n\r\n');
  if (head && head.length) target.write(head);
  target.pipe(clientSocket);
  clientSocket.pipe(target);
  target.on('error', () => clientSocket.destroy());
  clientSocket.on('error', () => target.destroy());
}

async function handlePlainProxy(req, res) {
  let parsed;
  try {
    parsed = new URL(req.url);
    if (parsed.protocol !== 'http:') throw new Error('unsupported scheme');
  } catch {
    res.writeHead(400, { connection: 'close' });
    res.end();
    return;
  }
  let records;
  try {
    const port = Number(parsed.port || 80);
    records = await resolvePublic(parsed.hostname);
    const headers = { ...req.headers, host: parsed.host };
    delete headers['proxy-connection'];
    delete headers['proxy-authorization'];
    const upstream = http.request(
      {
        host: parsed.hostname,
        port,
        method: req.method,
        path: `${parsed.pathname}${parsed.search}`,
        headers,
        lookup: (hostname, options, callback) => {
          if (options && options.all) {
            callback(
              null,
              records.map((record) => ({ address: record.address, family: record.family })),
            );
            return;
          }
          const chosen = records[0];
          callback(null, chosen.address, chosen.family);
        },
      },
      (upstreamRes) => {
        res.writeHead(upstreamRes.statusCode || 502, upstreamRes.headers);
        upstreamRes.pipe(res);
      },
    );
    upstream.on('error', () => {
      if (!res.headersSent) res.writeHead(502, { connection: 'close' });
      res.end();
    });
    req.pipe(upstream);
  } catch {
    res.writeHead(403, { connection: 'close' });
    res.end();
  }
}

async function handleUpgrade(req, socket, head) {
  let parsed;
  let target;
  try {
    const raw = /^https?:\/\//i.test(req.url)
      ? req.url
      : `http://${req.headers.host || ''}${req.url}`;
    parsed = new URL(raw);
    if (parsed.protocol !== 'http:') {
      throw new Error('unsupported scheme');
    }
    const port = Number(parsed.port || 80);
    const records = await resolvePublic(parsed.hostname);
    target = await connectAny(records, port);
  } catch {
    socket.destroy();
    return;
  }
  const headers = Object.entries(req.headers)
    .filter(
      ([name]) =>
        name.toLowerCase() !== 'proxy-connection' &&
        name.toLowerCase() !== 'proxy-authorization',
    )
    .map(([name, value]) => `${name}: ${Array.isArray(value) ? value.join(', ') : value}`)
    .join('\r\n');
  target.write(
    `${req.method} ${parsed.pathname}${parsed.search} HTTP/1.1\r\n${headers}\r\n\r\n`,
  );
  if (head && head.length) target.write(head);
  target.pipe(socket);
  socket.pipe(target);
  target.on('error', () => socket.destroy());
  socket.on('error', () => target.destroy());
}

function ensureEgressProxy() {
  if (egressProxy) return Promise.resolve(egressProxyPort);
  return new Promise((resolve, reject) => {
    const proxy = http.createServer((req, res) => {
      handlePlainProxy(req, res).catch(() => {
        if (!res.headersSent) res.writeHead(502, { connection: 'close' });
        res.end();
      });
    });
    proxy.on('connect', (req, socket, head) => {
      handleConnect(req, socket, head).catch(() => socket.destroy());
    });
    proxy.on('upgrade', (req, socket, head) => {
      handleUpgrade(req, socket, head).catch(() => socket.destroy());
    });
    proxy.on('error', reject);
    proxy.listen(0, '127.0.0.1', () => {
      egressProxy = proxy;
      egressProxyPort = proxy.address().port;
      resolve(egressProxyPort);
    });
  });
}

async function launchLocal() {
  const proxyPort = await ensureEgressProxy();
  return chromium.launch({
    headless: true,
    ...(desktop ? { channel: 'chrome', chromiumSandbox: true } : {}),
    args: [
      ...(desktop ? [] : ['--no-sandbox']),
      '--disable-dev-shm-usage',
      '--disable-gpu',
      '--disable-background-networking',
      '--disable-component-update',
      '--disable-default-apps',
      '--disable-sync',
      '--no-first-run',
      `--proxy-server=http://127.0.0.1:${proxyPort}`,
      '--proxy-bypass-list=<-loopback>',
      '--disable-quic',
      '--force-webrtc-ip-handling-policy=disable_non_proxied_udp',
    ],
  });
}

async function connectCdp() {
  if (!BROWSER_CDP_URL) {
    throw new HttpError(500, 'BROWSER_CDP_URL is required when BROWSER_PROVIDER=cdp');
  }
  return chromium.connectOverCDP(BROWSER_CDP_URL, {
    timeout: BROWSERBASE_TIMEOUT_MS,
  });
}

async function connectBrowserbase() {
  if (!BROWSERBASE_API_KEY || !BROWSERBASE_PROJECT_ID) {
    throw new HttpError(
      500,
      'BROWSERBASE_API_KEY and BROWSERBASE_PROJECT_ID are required when BROWSER_PROVIDER=browserbase',
    );
  }
  const response = await fetch(`${BROWSERBASE_BASE_URL}/v1/sessions`, {
    method: 'POST',
    headers: {
      'content-type': 'application/json',
      'x-bb-api-key': BROWSERBASE_API_KEY,
    },
    body: JSON.stringify({ projectId: BROWSERBASE_PROJECT_ID }),
    signal: AbortSignal.timeout(BROWSERBASE_TIMEOUT_MS),
  });
  const text = await response.text();
  if (!response.ok) {
    throw new HttpError(
      502,
      `browserbase session request returned ${response.status}: ${text.slice(0, 500)}`,
    );
  }
  let payload;
  try {
    payload = JSON.parse(text);
  } catch (error) {
    throw new HttpError(502, `browserbase returned invalid JSON: ${error.message}`);
  }
  if (!payload.connectUrl) {
    throw new HttpError(502, 'browserbase did not return a connectUrl');
  }
  remoteSessionId = payload.id || null;
  return chromium.connectOverCDP(payload.connectUrl, {
    timeout: BROWSERBASE_TIMEOUT_MS,
  });
}

async function getBrowser() {
  if (browser && browser.isConnected()) return browser;
  remoteSessionId = null;
  if (BROWSER_PROVIDER === 'browserbase') {
    browser = await connectBrowserbase();
  } else if (BROWSER_PROVIDER === 'cdp') {
    browser = await connectCdp();
  } else if (BROWSER_PROVIDER === 'local') {
    browser = await launchLocal();
  } else {
    throw new HttpError(
      500,
      `unsupported BROWSER_PROVIDER '${BROWSER_PROVIDER}' (expected local, cdp or browserbase)`,
    );
  }
  return browser;
}

function isPrivateV4(address) {
  const parts = address.split('.').map(Number);
  if (parts.length !== 4 || parts.some((n) => !Number.isInteger(n) || n < 0 || n > 255)) {
    return true;
  }
  const [a, b] = parts;
  if (a === 0 || a === 10 || a === 127) return true;
  if (a === 100 && b >= 64 && b <= 127) return true;
  if (a === 169 && b === 254) return true;
  if (a === 172 && b >= 16 && b <= 31) return true;
  if (a === 192 && b === 168) return true;
  if (a === 192 && (b === 0 || b === 88)) return true;
  if (a === 198 && (b === 18 || b === 19 || b === 51)) return true;
  if (a === 203 && b === 0) return true;
  if (a >= 224) return true;
  return false;
}

function isPrivateV6(address) {
  const value = address.toLowerCase();
  if (value === '::' || value === '::1') return true;
  if (/^f[cd][0-9a-f]{2}:/.test(value)) return true;
  if (/^fe[89ab][0-9a-f]:/.test(value)) return true;
  if (/^ff[0-9a-f]{2}:/.test(value)) return true;
  if (value.startsWith('2001:db8:')) return true;
  if (value.startsWith('::ffff:')) return true;
  if (value.startsWith('64:ff9b:')) return true;
  if (value.startsWith('2002:')) return true;
  return false;
}

function isPrivateIp(address) {
  const family = net.isIP(address);
  if (family === 4) return isPrivateV4(address);
  if (family === 6) return isPrivateV6(address);
  return true;
}

async function assertPublicUrl(raw) {
  let parsed;
  try {
    parsed = new URL(String(raw));
  } catch {
    throw badRequest('url must be a valid http(s) URL');
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    throw badRequest('only http(s) URLs are allowed');
  }
  const host = parsed.hostname.replace(/^\[|\]$/g, '').toLowerCase();
  if (
    !host ||
    host === 'localhost' ||
    host.endsWith('.localhost') ||
    host === 'metadata.google.internal'
  ) {
    throw badRequest('private, loopback and link-local hosts are blocked');
  }
  if (net.isIP(host)) {
    if (isPrivateIp(host)) {
      throw badRequest('private, loopback and link-local hosts are blocked');
    }
    return parsed;
  }

  const cached = dnsCache.get(host);
  if (cached && cached.expires > Date.now()) {
    if (cached.private) {
      throw badRequest('private, loopback and link-local hosts are blocked');
    }
    return parsed;
  }

  let records;
  try {
    records = await dns.lookup(host, { all: true, verbatim: true });
  } catch {
    dnsCache.set(host, { expires: Date.now() + DNS_CACHE_MS, private: true });
    throw badRequest('hostname could not be resolved');
  }
  if (!records.length || records.some((record) => isPrivateIp(record.address))) {
    dnsCache.set(host, { expires: Date.now() + DNS_CACHE_MS, private: true });
    throw badRequest('private, loopback and link-local hosts are blocked');
  }
  dnsCache.set(host, { expires: Date.now() + DNS_CACHE_MS, private: false });
  return parsed;
}

async function guardRoute(route, session) {
  const raw = route.request().url();
  try {
    const parsed = new URL(raw);
    if (parsed.protocol === 'data:' || parsed.protocol === 'blob:') {
      return route.continue();
    }
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      return route.abort();
    }
    if (session.place && (parsed.origin!==session.place.site || Date.now()>=session.place.until)) return route.abort();
    await assertPublicUrl(raw);
    return route.continue();
  } catch {
    return route.abort();
  }
}

function attachDiagnostics(session, page) {
  const record = (type, text) => {
    if (session.private) return;
    if (session.consoleLogs.length >= 1000) session.consoleLogs.shift();
    session.consoleLogs.push({
      type,
      text: String(text).slice(0, 4000),
      url: page.url(),
      at: new Date().toISOString(),
    });
  };
  page.on('console', (message) => {
    try {
      record(message.type(), message.text());
    } catch {
    }
  });
  page.on('pageerror', (error) => {
    try {
      record('pageerror', error && error.message ? error.message : error);
    } catch {
    }
  });
}

function attachDialogHandler(session, page) {
  page.on('dialog', (dialog) => {
    if (session.private) { dialog.dismiss().catch(() => {}); return; }
    try {
      if (session.dialogs.length >= 100) session.dialogs.shift();
      session.dialogs.push({
        type: dialog.type(),
        message: String(dialog.message() || '').slice(0, 4_000),
        default_value: String(dialog.defaultValue() || '').slice(0, 4_000),
        url: page.url(),
        at: new Date().toISOString(),
      });
      const once = session.dialogOnce;
      session.dialogOnce = null;
      const accept = Boolean(once && once.accept === true);
      const promptText =
        once && typeof once.prompt_text === 'string' ? once.prompt_text.slice(0, 4_000) : undefined;
      const handled = accept ? dialog.accept(promptText) : dialog.dismiss();
      handled.catch(() => {});
    } catch {
      dialog.dismiss().catch(() => {});
    }
  });
}

async function newPage(session) {
  const page = await session.context.newPage();
  page.setDefaultTimeout(ACTION_TIMEOUT_MS);
  page.setDefaultNavigationTimeout(NAV_TIMEOUT_MS);
  attachDialogHandler(session, page);
  attachDiagnostics(session, page);
  return page;
}

async function createSession(id) {
  if (sessions.size >= MAX_SESSIONS) {
    let oldestId = null;
    let oldestAt = Infinity;
    for (const [key, session] of sessions) {
      if (!session.hold && session.lastUsed < oldestAt) {
        oldestAt = session.lastUsed;
        oldestId = key;
      }
    }
    if (oldestId) await closeSession(oldestId);
    else throw badRequest('all browser sessions are in use');
  }

  const activeBrowser = await getBrowser();
  const options = {
    viewport: VIEWPORT,
    acceptDownloads: true,
    ignoreHTTPSErrors: false,
    serviceWorkers: 'block',
  };
  if (process.env.BROWSER_USER_AGENT) {
    options.userAgent = process.env.BROWSER_USER_AGENT;
  }
  const context = await activeBrowser.newContext(options);
  await context.route('**/*', route => guardRoute(route, session));
  const session = {
    id,
    context,
    pages: [],
    active: 0,
    lastUsed: Date.now(),
    queue: Promise.resolve(),
    consoleLogs: [],
    dialogs: [],
    dialogOnce: null,
  };
  if (context.routeWebSocket) await context.routeWebSocket('**/*', ws => {
    if (session.place && (new URL(ws.url()).origin.replace(/^wss:/,'https:')!==session.place.site || Date.now()>=session.place.until)) return ws.close();
    ws.connectToServer();
  });
  const page = await newPage(session);
  session.pages.push(page);
  sessions.set(id, session);
  return session;
}

async function closeSession(id) {
  const session = sessions.get(id);
  if (!session) return false;
  sessions.delete(id);
  await session.queue.catch(() => {});
  await session.context.close().catch(() => {});
  return true;
}

function enqueue(session, task) {
  const run = session.queue.then(task, task);
  session.queue = run.then(
    () => {},
    () => {},
  );
  return run;
}

function requireString(value, name) {
  const text = typeof value === 'string' ? value.trim() : '';
  if (!text) throw badRequest(`${name} is required`);
  return text;
}

function clampNumber(value, minimum, maximum, fallback) {
  const number = Number(value);
  if (!Number.isFinite(number)) return fallback;
  return Math.min(maximum, Math.max(minimum, Math.trunc(number)));
}

async function settle(page) {
  await page.waitForLoadState('domcontentloaded', { timeout: 5_000 }).catch(() => {});
  await page.waitForTimeout(300);
}

async function snapshot(page, format) {
  const url = page.url();
  const title = await page.title().catch(() => '');
  if (format === 'html') {
    const html = await page.content();
    return {
      url,
      title,
      html: html.slice(0, MAX_HTML_CHARS),
      truncated: html.length > MAX_HTML_CHARS,
    };
  }
  const text = await page
    .locator('body')
    .innerText({ timeout: ACTION_TIMEOUT_MS })
    .catch(() => '');
  const interactive = await page
    .evaluate(() => {
      const selectorFor = (element) => {
        if (element.id) return `#${CSS.escape(element.id)}`;
        const name = element.getAttribute('name');
        if (name) {
          return `${element.tagName.toLowerCase()}[name="${CSS.escape(name)}"]`;
        }
        const parts = [];
        let node = element;
        while (node && node.nodeType === 1 && parts.length < 5) {
          let part = node.tagName.toLowerCase();
          if (node.id) {
            parts.unshift(`#${CSS.escape(node.id)}`);
            break;
          }
          const parent = node.parentElement;
          if (parent) {
            const siblings = [...parent.children].filter(
              (child) => child.tagName === node.tagName,
            );
            if (siblings.length > 1) {
              part += `:nth-of-type(${siblings.indexOf(node) + 1})`;
            }
          }
          parts.unshift(part);
          node = node.parentElement;
        }
        return parts.join(' > ');
      };

      const items = [];
      const nodes = document.querySelectorAll(
        'a[href],button,input,textarea,select,[role="button"],[role="link"]',
      );
      for (const element of nodes) {
        if (items.length >= 80) break;
        const rect = element.getBoundingClientRect();
        if (rect.width === 0 || rect.height === 0) continue;
        const tag = element.tagName.toLowerCase();
        const type = (element.getAttribute('type') || '').toLowerCase();
        const safeValue =
          tag === 'input' && ['button', 'submit', 'reset'].includes(type)
            ? element.value
            : '';
        const label = (
          element.innerText ||
          safeValue ||
          element.getAttribute('aria-label') ||
          element.getAttribute('placeholder') ||
          ''
        )
          .trim()
          .slice(0, 120);
        items.push({
          tag,
          type,
          text: label,
          selector: selectorFor(element),
          href: element.href || '',
        });
      }
      return items;
    })
    .catch(() => []);
  return {
    url,
    title,
    text: text.slice(0, MAX_TEXT_CHARS),
    truncated: text.length > MAX_TEXT_CHARS,
    interactive,
  };
}

function activePage(session) {
  return session.pages[session.active];
}

async function runAction(session, action, body, target) {
  const page = activePage(session);
  session.lastUsed = Date.now();

  switch (action) {
    case 'open': {
      const url = requireString(body.url, 'url');
      await assertPublicUrl(url);
      const waitMs = clampNumber(body.wait_ms, 0, 10_000, 0);
      let response;
      try {
        response = await page.goto(url, {
          waitUntil: 'domcontentloaded',
          timeout: NAV_TIMEOUT_MS,
        });
      } catch (error) {
        throw badRequest(`navigation failed: ${error.message || error}`);
      }
      if (waitMs > 0) await page.waitForTimeout(waitMs);
      const result = await snapshot(page, body.format === 'html' ? 'html' : 'text');
      result.status = response ? response.status() : null;
      return result;
    }
    case 'snapshot': {
      return snapshot(page, body.format === 'html' ? 'html' : 'text');
    }
    case 'click': {
      const selector = requireString(body.selector, 'selector');
      try {
        await (target ?? page.locator(selector).first()).click({ timeout: ACTION_TIMEOUT_MS });
      } catch (error) {
        throw badRequest(`click failed: ${error.message || error}`);
      }
      await settle(page);
      return snapshot(page, 'text');
    }
    case 'type': {
      const selector = requireString(body.selector, 'selector');
      const text = typeof body.text === 'string' ? body.text : '';
      if (text.length > 20_000) throw badRequest('text is too long');
      const locator = target ?? page.locator(selector).first();
      try {
        await locator.fill(text, { timeout: ACTION_TIMEOUT_MS });
        if (body.submit === true) {
          if (target) {
            const current = await inspectEffect(page, action, body, ACTION_TIMEOUT_MS);
            try {
              if (current.effect.version !== body.checked_target.version ||
                  !await target.evaluate((node, other) => node === other, current.handle)) {
                throw badRequest('输入后网页控件已变化，请重新核对。');
              }
            } finally {
              await current.handle.dispose();
            }
          }
          await locator.press('Enter', { timeout: ACTION_TIMEOUT_MS });
          await settle(page);
        }
      } catch (error) {
        throw badRequest(`type failed: ${error.message || error}`);
      }
      return snapshot(page, 'text');
    }
    case 'back':
    case 'forward': {
      let response;
      try {
        response =
          action === 'back'
            ? await page.goBack({ waitUntil: 'domcontentloaded', timeout: NAV_TIMEOUT_MS })
            : await page.goForward({ waitUntil: 'domcontentloaded', timeout: NAV_TIMEOUT_MS });
      } catch (error) {
        throw badRequest(`${action} failed: ${error.message || error}`);
      }
      if (!response) throw badRequest(`no ${action} history entry`);
      const result = await snapshot(page, 'text');
      result.status = response.status();
      return result;
    }
    case 'press': {
      const key = requireString(body.key, 'key');
      if (key.length > 64) throw badRequest('key is too long');
      try {
        await (target ?? page.keyboard).press(key, { timeout: ACTION_TIMEOUT_MS });
      } catch (error) {
        throw badRequest(`press failed: ${error.message || error}`);
      }
      await settle(page);
      return snapshot(page, 'text');
    }
    case 'scroll': {
      const direction = body.direction === 'up' ? 'up' : 'down';
      const amount = clampNumber(body.amount, 1, 20_000, 600);
      const delta = direction === 'up' ? -amount : amount;
      const position = await page
        .evaluate((dy) => {
          window.scrollBy(0, dy);
          return {
            x: Math.round(window.scrollX),
            y: Math.round(window.scrollY),
            height: Math.round(document.documentElement.scrollHeight),
          };
        }, delta)
        .catch(() => ({ x: 0, y: 0, height: 0 }));
      return {
        url: page.url(),
        title: await page.title().catch(() => ''),
        direction,
        amount,
        scroll_x: position.x,
        scroll_y: position.y,
        scroll_height: position.height,
      };
    }
    case 'console': {
      const limit = clampNumber(body.limit, 1, 500, 100);
      return {
        url: page.url(),
        title: await page.title().catch(() => ''),
        count: session.consoleLogs.length,
        logs: session.consoleLogs.slice(-limit),
      };
    }
    case 'get_images': {
      const limit = clampNumber(body.limit, 1, 100, 50);
      const images = await page
        .evaluate((max) => {
          return Array.from(document.images)
            .slice(0, max)
            .map((image) => ({
              src: image.currentSrc || image.src || '',
              alt: (image.alt || '').slice(0, 500),
              width: image.naturalWidth || 0,
              height: image.naturalHeight || 0,
            }))
            .filter((image) => image.src);
        }, limit)
        .catch(() => []);
      return {
        url: page.url(),
        title: await page.title().catch(() => ''),
        count: images.length,
        images,
      };
    }
    case 'tabs': {
      const tabs = [];
      for (let index = 0; index < session.pages.length; index += 1) {
        const item = session.pages[index];
        tabs.push({
          index,
          url: item.url(),
          title: await item.title().catch(() => ''),
          active: index === session.active,
        });
      }
      return { tabs, active: session.active };
    }
    case 'tab_new': {
      const added = await newPage(session);
      session.pages.push(added);
      session.active = session.pages.length - 1;
      if (body.url) {
        const url = requireString(body.url, 'url');
        await assertPublicUrl(url);
        await added.goto(url, {
          waitUntil: 'domcontentloaded',
          timeout: NAV_TIMEOUT_MS,
        });
      }
      return snapshot(added, body.format === 'html' ? 'html' : 'text');
    }
    case 'tab_switch': {
      const index = clampNumber(body.index, 0, session.pages.length - 1, 0);
      if (!session.pages[index]) throw badRequest('tab index out of range');
      session.active = index;
      return snapshot(session.pages[index], body.format === 'html' ? 'html' : 'text');
    }
    case 'tab_close': {
      if (session.pages.length <= 1) throw badRequest('cannot close the last tab');
      const index = clampNumber(body.index, 0, session.pages.length - 1, session.active);
      const [closed] = session.pages.splice(index, 1);
      await closed.close().catch(() => {});
      if (session.active >= session.pages.length) {
        session.active = session.pages.length - 1;
      }
      return snapshot(activePage(session), 'text');
    }
    case 'download': {
      const selector = requireString(body.selector, 'selector');
      let download;
      try {
        [download] = await Promise.all([
          page.waitForEvent('download', { timeout: ACTION_TIMEOUT_MS }),
          (target ?? page.locator(selector).first()).click({ timeout: ACTION_TIMEOUT_MS }),
        ]);
      } catch (error) {
        throw badRequest(`download failed: ${error.message || error}`);
      }
      const path = await download.path();
      if (!path) throw new HttpError(500, 'download path is unavailable');
      const data = await fs.readFile(path);
      if (data.length > MAX_SCREENSHOT_BYTES) {
        await download.delete().catch(() => {});
        throw new HttpError(413, 'download is too large');
      }
      const result = {
        filename: download.suggestedFilename(),
        bytes: data.length,
        data_base64: data.toString('base64'),
      };
      await download.delete().catch(() => {});
      return result;
    }
    case 'exec': {
      const code = requireString(body.code, 'code');
      if (code.length > MAX_EXEC_CODE_CHARS) throw badRequest('code is too long');
      const client = await session.context.newCDPSession(page);
      try {
        const evaluated = await client.send('Runtime.evaluate', {
          expression: code,
          returnByValue: true,
          awaitPromise: true,
          userGesture: true,
        });
        if (evaluated.exceptionDetails) {
          const detail =
            evaluated.exceptionDetails.exception?.description ||
            evaluated.exceptionDetails.text ||
            'JavaScript evaluation failed';
          throw badRequest(`exec failed: ${detail}`.slice(0, 4_000));
        }
        const value = evaluated.result ? evaluated.result.value : null;
        const serialized = JSON.stringify(value);
        if (serialized && serialized.length > MAX_CDP_RESULT_CHARS) {
          throw new HttpError(413, 'exec result is too large');
        }
        return {
          url: page.url(),
          title: await page.title().catch(() => ''),
          type: evaluated.result ? evaluated.result.type : null,
          result: value,
        };
      } finally {
        await client.detach().catch(() => {});
      }
    }
    case 'cdp': {
      const method = requireString(body.method, 'method');
      if (!CDP_METHODS.has(method)) {
        throw badRequest(`CDP method is not allowed: ${method}`);
      }
      const params = body.params === undefined ? {} : body.params;
      if (!params || typeof params !== 'object' || Array.isArray(params)) {
        throw badRequest('params must be an object');
      }
      const client = await session.context.newCDPSession(page);
      try {
        const result = await client.send(method, params);
        const serialized = JSON.stringify(result);
        if (serialized && serialized.length > MAX_CDP_RESULT_CHARS) {
          throw new HttpError(413, 'CDP result is too large');
        }
        return { url: page.url(), method, result };
      } catch (error) {
        if (error instanceof HttpError) throw error;
        throw badRequest(`CDP call failed: ${error.message || error}`.slice(0, 4_000));
      } finally {
        await client.detach().catch(() => {});
      }
    }
    case 'dialog': {
      const operation = typeof body.operation === 'string' ? body.operation : 'list';
      if (operation === 'once') {
        session.dialogOnce = {
          accept: body.accept === true,
          prompt_text: typeof body.prompt_text === 'string' ? body.prompt_text : undefined,
        };
        return { armed: true, accept: session.dialogOnce.accept };
      }
      if (operation === 'clear') {
        session.dialogs = [];
        session.dialogOnce = null;
        return { cleared: true };
      }
      if (operation !== 'list') {
        throw badRequest('dialog operation must be list, once or clear');
      }
      const limit = clampNumber(body.limit, 1, 100, 20);
      return {
        url: page.url(),
        title: await page.title().catch(() => ''),
        count: session.dialogs.length,
        armed: Boolean(session.dialogOnce),
        dialogs: session.dialogs.slice(-limit),
      };
    }
    case 'vault_fill': {
      const username = typeof body.username === 'string' ? body.username : '';
      const password = typeof body.password === 'string' ? body.password : '';
      if (!username && !password) throw badRequest('credential is empty');
      const site = typeof body.site === 'string'
        ? body.site.trim().toLowerCase().replace(/\.$/, '')
        : '';
      if (!site) throw badRequest('site is required for vault_fill');
      let currentHost = '';
      try {
        currentHost = new URL(page.url()).hostname.toLowerCase().replace(/\.$/, '');
      } catch {
        currentHost = '';
      }
      const sameSite =
        currentHost === site ||
        currentHost === `www.${site}` ||
        site === `www.${currentHost}`;
      if (!sameSite) {
        throw badRequest(
          `saved credential is for ${site}, but the current page is ${currentHost || 'not a web page'}`
        );
      }
      const savedScheme = typeof body.scheme === 'string'
        ? body.scheme.trim().toLowerCase()
        : '';
      if (savedScheme && savedScheme !== 'http' && savedScheme !== 'https') {
        throw badRequest('scheme must be http or https');
      }
      if (savedScheme) {
        const currentScheme = new URL(page.url()).protocol.replace(/:$/, '');
        if (currentScheme !== savedScheme) {
          throw badRequest(
            `saved credential is for ${savedScheme}, but the current page uses ${currentScheme}`
          );
        }
      }
      if (body.port !== undefined && body.port !== null) {
        const savedPort = Number(body.port);
        if (!Number.isInteger(savedPort) || savedPort < 1 || savedPort > 65_535) {
          throw badRequest('port must be a valid TCP port');
        }
        const current = new URL(page.url());
        const currentPort = Number(
          current.port || (current.protocol === 'https:' ? 443 : 80)
        );
        if (currentPort !== savedPort) {
          throw badRequest(
            `saved credential is for port ${savedPort}, but the current page uses ${currentPort}`
          );
        }
      }
      const fill = async (locator, value, label) => {
        if (!value) return false;
        if ((await locator.count().catch(() => 0)) === 0) return false;
        try {
          await locator.first().fill(value, { timeout: ACTION_TIMEOUT_MS });
          return true;
        } catch (error) {
          throw badRequest(`${label} field could not be filled: ${error.message || error}`);
        }
      };
      const usernameSelector =
        typeof body.username_selector === 'string' && body.username_selector.trim()
          ? body.username_selector.trim()
          : null;
      const passwordSelector =
        typeof body.password_selector === 'string' && body.password_selector.trim()
          ? body.password_selector.trim()
          : null;
      const userFilled = await fill(
        usernameSelector
          ? page.locator(usernameSelector)
          : page.locator(
              'input[autocomplete="username"], input[type="email"], input[name*="user" i], input[name*="email" i]',
            ),
        username,
        'username',
      );
      const passwordFilled = await fill(
        passwordSelector ? page.locator(passwordSelector) : page.locator('input[type="password"]'),
        password,
        'password',
      );
      if (!passwordFilled) throw badRequest('password field was not found');
      if (body.submit === true) {
        await page.keyboard.press('Enter', { timeout: ACTION_TIMEOUT_MS });
        await settle(page);
      }
      const result = await snapshot(page, 'text');
      result.username_filled = userFilled;
      result.password_filled = passwordFilled;
      return result;
    }
    case 'screenshot': {
      const fullPage = body.full_page === true;
      const png = await page.screenshot({
        type: 'png',
        fullPage,
        animations: 'disabled',
        timeout: ACTION_TIMEOUT_MS,
      });
      if (png.length > MAX_SCREENSHOT_BYTES) {
        throw new HttpError(413, 'screenshot is too large');
      }
      const viewport = page.viewportSize() || VIEWPORT;
      let width = viewport.width;
      let height = viewport.height;
      if (fullPage) {
        const size = await page
          .evaluate(() => ({
            width: document.documentElement.scrollWidth,
            height: document.documentElement.scrollHeight,
          }))
          .catch(() => ({ width: viewport.width, height: viewport.height }));
        width = size.width;
        height = size.height;
      }
      return {
        url: page.url(),
        title: await page.title().catch(() => ''),
        png_base64: png.toString('base64'),
        bytes: png.length,
        width,
        height,
      };
    }
    default:
      throw badRequest('unknown action');
  }
}

async function handleAction(body, signal) {
  const action = requireString(body.action, 'action');
  const sessionId = requireString(body.session, 'session');
  if (sessionId.length > 200) throw badRequest('session is too long');

  const current = sessions.get(sessionId);
  if (current?.owner && current.owner !== body.owner) throw notFound('browser session unavailable');
  if (action === 'user_handoff') {
    if (!current || BROWSER_PROVIDER !== 'local') return { role:'missing' };
    if (body.operation === 'clear') {
      if (body.if_place && current.place?.id!==body.if_place) return { role:'missing' };
      if (current.owner !== body.owner || (body.task && body.task!==current.task)) return { role:'missing' };
      await closeSession(sessionId);
      return { role:'closed' };
    }
    return enqueue(current, async () => {
      try { return await handoff.control(current, activePage(current), body); }
      catch { return { role:'unavailable' }; }
    });
  }
  if (current?.hold && current.task===body.task) throw badRequest('browser is paused');
  if (action === 'close') {
    return { closed: await closeSession(sessionId) };
  }
  if (
    ![
      'open',
      'back',
      'forward',
      'snapshot',
      'click',
      'type',
      'press',
      'scroll',
      'console',
      'get_images',
      'screenshot',
      'tabs',
      'tab_new',
      'tab_switch',
      'tab_close',
      'download',
      'cdp',
      'exec',
      'dialog',
      'vault_fill',
      'inspect_effect',
    ].includes(action)
  ) {
    throw badRequest('unknown action');
  }

  let session;
  if (action === 'open') {
    await assertPublicUrl(requireString(body.url, 'url'));
    if (current && ((current.private && current.task!==body.task) || current.place?.id!==body.environment?.id)) await closeSession(sessionId);
    session = sessions.get(sessionId) || (await createSession(sessionId));
  } else {
    session = sessions.get(sessionId);
    if (!session) throw notFound('no open browser session; call open first');
  }

  return enqueue(session, async () => {
    signal?.throwIfAborted();
    if (session.hold || (session.private && session.task!==body.task)) throw badRequest('browser is paused');
    if (session.owner && session.owner!==body.owner) throw notFound('browser session unavailable');
    session.owner=body.owner; session.task=body.task;
    if (session.place && session.place.id!==body.environment?.id) throw badRequest('browser authorization changed');
    if (body.environment) {
      const {id,site,until}=body.environment;
      const expiry=Date.parse(until);
      if (BROWSER_PROVIDER!=='local'||!id||!site?.startsWith('https://')||!(expiry>Date.now())||
          (!session.place && (action!=='open'||!body.saved?.cookies?.length||body.saved.site!==site))||
          (body.url && new URL(body.url).origin!==site)) throw badRequest('check the selected site and login');
      session.place={id, site, until:expiry};
    }
    if (action==='open' && body.saved && !session.private && body.saved.site===new URL(body.url).origin && Array.isArray(body.saved.cookies)) {
      const url=new URL(body.url);
      const cookies=body.saved.cookies.filter(c=>url.protocol==='https:'&&c.secure&&c.httpOnly&&c.domain===url.hostname);
      if (cookies.length) {
        session.private=true;
        await session.context.addCookies(cookies).catch(()=>{throw badRequest('login has expired');});
      }
    }
    if (session.private && ['exec','cdp','console','dialog'].includes(action)) throw badRequest('use browser navigation after handoff');
    if (session.returnSite && session.returnSite!==handoff.site(activePage(session))) throw badRequest('browser site changed');
    const preview = action === 'inspect_effect';
    let target;
    let result;
    const abort=()=>{
      if(sessions.get(sessionId)===session && session.task===body.task && session.owner===body.owner && !session.hold) void closeSession(sessionId).catch(()=>{});
    };
    signal?.addEventListener('abort',abort,{once:true});
    try {
      signal?.throwIfAborted();
      if (preview || body.checked_target) {
        const inspected = await inspectEffect(activePage(session), preview ? body.operation : action, body, ACTION_TIMEOUT_MS);
        target = inspected.handle;
        if (preview) return inspected.effect;
        if (inspected.effect.version !== body.checked_target.version || inspected.effect.kind !== body.checked_target.kind) {
          throw badRequest('网页控件已变化，请重新核对。');
        }
      }
      session.returnSite=null;
      signal?.throwIfAborted();
      result = await runAction(session, action, body, target);
    } finally {
      signal?.removeEventListener('abort',abort);
      await target?.dispose();
    }
    if (session.place && (session.place.until<=Date.now() || (session.pages.length && handoff.site(activePage(session))!==session.place.site))) throw badRequest('check the selected site and login');
    return result;
  });
}

function readJson(req, limit) {
  return new Promise((resolve, reject) => {
    let size = 0;
    const chunks = [];
    req.on('data', (chunk) => {
      size += chunk.length;
      if (size > limit) {
        reject(new HttpError(413, 'request body is too large'));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => {
      try {
        const raw = Buffer.concat(chunks).toString('utf8');
        resolve(raw ? JSON.parse(raw) : {});
      } catch {
        reject(badRequest('request body must be valid JSON'));
      }
    });
    req.on('error', reject);
  });
}

function authorized(req) {
  if (!TOKEN) return false;
  const supplied = String(req.headers['x-browser-token'] || '');
  if (supplied.length !== TOKEN.length) return false;
  return crypto.timingSafeEqual(Buffer.from(supplied), Buffer.from(TOKEN));
}

function send(res, status, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    'content-type': 'application/json; charset=utf-8',
    'content-length': Buffer.byteLength(body),
    'cache-control': 'no-store',
  });
  res.end(body);
}

const server = http.createServer(async (req, res) => {
  if (req.method === 'GET' && req.url === '/health') {
    return send(res, 200, {
      status: 'ok',
      service: 'browser',
      provider: BROWSER_PROVIDER,
      remote_session_id: remoteSessionId,
      sessions: sessions.size,
      browser: Boolean(browser && browser.isConnected()),
    });
  }
  if (req.method !== 'POST' || req.url !== '/browser/action') {
    return send(res, 404, { error: 'not found' });
  }
  if (!authorized(req)) {
    return send(res, 401, { error: 'invalid browser token' });
  }
  try {
    const body = await readJson(req, MAX_BODY_BYTES);
    const controller=new AbortController();
    res.once('close',()=>{if(!res.writableEnded)controller.abort();});
    if(res.destroyed)return;
    const result = await handleAction(body, controller.signal);
    return send(res, 200, result);
  } catch (error) {
    const status = Number(error.status) || 500;
    if (status >= 500) console.error('browser action failed', status);
    return send(res, status, { error: error.message || String(error) });
  }
});

server.headersTimeout = 35_000;
server.requestTimeout = 120_000;
server.keepAliveTimeout = 10_000;

const sweeper = setInterval(() => {
  const now = Date.now();
  for (const [id, session] of sessions) {
    if (now - session.lastUsed > IDLE_MS) {
      closeSession(id).catch(() => {});
    }
  }
}, 60_000);
sweeper.unref();

async function releaseBrowserbaseSession() {
  if (BROWSER_PROVIDER !== 'browserbase' || !remoteSessionId) return;
  const id = remoteSessionId;
  remoteSessionId = null;
  await fetch(`${BROWSERBASE_BASE_URL}/v1/sessions/${encodeURIComponent(id)}`, {
    method: 'POST',
    headers: {
      'content-type': 'application/json',
      'x-bb-api-key': BROWSERBASE_API_KEY,
    },
    body: JSON.stringify({
      projectId: BROWSERBASE_PROJECT_ID,
      status: 'REQUEST_RELEASE',
    }),
    signal: AbortSignal.timeout(BROWSERBASE_TIMEOUT_MS),
  }).catch(() => {});
}

async function shutdown() {
  server.close();
  if (egressProxy) egressProxy.close();
  await Promise.all([...sessions.keys()].map((id) => closeSession(id)));
  if (browser) await browser.close().catch(() => {});
  await releaseBrowserbaseSession();
  process.exit(0);
}

process.on('SIGTERM', shutdown);
process.on('SIGINT', shutdown);

async function checkDesktopBrowser() {
  const session = await createSession("check");
  const page = activePage(session);
  await page.setContent("<main><button>检查本机浏览器</button></main>");
  await page.getByRole("button", { name: "检查本机浏览器" }).click();
  const text = await page.locator("main").innerText();
  if (text !== "检查本机浏览器") throw Error("页面内容异常");
  console.log("本机浏览器独立会话检查通过");
  await shutdown();
}

if (desktop && process.argv.includes("--check-desktop")) {
  checkDesktopBrowser().catch(error => {
    console.error(error.message);
    process.exit(1);
  });
} else {
  if (desktop) {
    process.stdin.once('end', shutdown);
    process.stdin.resume();
  }
  server.listen(desktop ? 0 : PORT, desktop ? '127.0.0.1' : process.env.BROWSER_BIND || '0.0.0.0', () => {
    if (desktop) {
      console.log(JSON.stringify({ port: server.address().port, token: TOKEN }));
      return;
    }
    console.log(`browser sidecar listening on :${PORT}`);
  });
}
