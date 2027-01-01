'use strict';

const { createHash } = require('node:crypto');

const consequential = /(?:删除|清空|移除|发送|发布|付款|支付|下单|购买|确认|提交|授权|允许|转账|登录|注销|退订|订阅|邀请|共享|分享|上传|保存更改|执行|撤销|拒绝|同意)|\b(?:delete|remove|clear|erase|send|post|publish|pay|payment|checkout|order|purchase|buy|confirm|authorize|grant|allow|transfer|login|logout|sign in|sign out|unsubscribe|subscribe|invite|share|upload|save changes|execute|revoke|deny|approve|accept|cancel|destroy|reset)\b/i;
const sensitive = /密码|口令|验证码|卡号|安全码|password|passcode|one-time-code|(?:^|[^a-z])(?:otp|cvv)(?:$|[^a-z])|cc-|credit.card|card.number|secret|api.key/i;

function classify(op, body, m) {
  const key = op === 'press' ? body.key : '';
  const editing = op === 'type' || (op === 'press' && m.editable && key !== 'Enter');
  if (m.secret && (editing || key === 'Enter')) return 'credentials';
  if (editing && m.autoSubmit) return 'commit';
  if (editing && !body.submit) {
    if (op === 'type' || key.length === 1 || ['Space', 'Backspace', 'Delete'].includes(key)) return 'edit';
    if (['Control+a', 'Meta+a', 'Control+c', 'Meta+c'].includes(key)) return 'navigate';
    return 'unknown';
  }
  if (op === 'press' && !['Enter', 'Space'].includes(key)) return 'unknown';
  const target = decodeURIComponentSafe(m.href || m.destination || '');
  const link = m.local && m.href && !m.submit && !m.handler;
  const route = link ? new URL(m.href) : null;
  const path = route ? decodeURIComponentSafe(route.pathname).replace(/\/(post|order)\/(?=[0-9]+(?:\/|$))/gi, '/') : target;
  const destination = route ? path + ' ' + route.search + ' ' + route.hash : path;
  const control = link ? m.label.replace(/已(?:发送|删除|发布|付款|支付|提交|购买|确认|授权|订阅|分享|上传|撤销|拒绝|同意)/g, '') : m.label;
  const label = (control + ' ' + decodeURIComponentSafe(destination)).replace(/([a-z])([A-Z])/g, '$1 $2').replace(/[_-]/g, ' ');
  if (consequential.test(label) || m.handler) return 'commit';
  const submitting = Boolean(body.submit || m.submit || (key === 'Enter' && m.editable));
  if (submitting) return m.search && op !== 'download' ? 'search' : 'submit';
  if (op === 'download' || m.download || (m.href && /\.(?:exe|msi|dmg|pkg|sh|bat|cmd|ps1|js|jar|app|apk|pdf|csv|xlsx?|docx?|pptx?|png|jpe?g|txt|zip)(?:[?#]|$)/i.test(target))) {
    if (!m.local || /\.(?:exe|msi|dmg|pkg|sh|bat|cmd|ps1|js|jar|app|apk)(?:[?#]|$)/i.test(target)) return 'external_download';
    return m.download || /\.(?:pdf|csv|xlsx?|docx?|pptx?|png|jpe?g|txt|zip)(?:[?#]|$)/i.test(target) ? 'download' : 'unknown';
  }
  if (m.local || m.expandable || m.editable) return 'navigate';
  if (/^(?:保存草稿|save draft)$/i.test(m.text)) return 'draft';
  return 'unknown';
}

function decodeURIComponentSafe(text) {
  try { return decodeURIComponent(text); } catch { return text; }
}

async function inspectEffect(page, operation, body, timeout) {
  if (!['click', 'type', 'press', 'download'].includes(operation)) throw new Error('unknown interaction');
  const handle = operation === 'press'
    ? (await page.evaluateHandle(() => document.activeElement)).asElement()
    : await page.locator(body.selector).first().elementHandle({ timeout: Math.min(timeout, 3000) });
  if (!handle) throw new Error('no active control');
  try {
    const meta = await handle.evaluate(element => {
      const el = element.closest('button,a[href],input,textarea,select,summary,[role],[contenteditable]') || element;
      const form = el.form;
      const href = el.matches('a[href]') ? el.href : '';
      const destination = el.hasAttribute('formaction') ? el.formAction : form?.action;
      const method = (el.hasAttribute('formmethod') ? el.formMethod : form?.method)?.toLowerCase();
      const text = (el.innerText || (el.matches('input[type=submit],input[type=button]') && el.value) || '').trim().slice(0, 512);
      const fields = [el.id, el.name, el.type, el.autocomplete, el.placeholder, el.title, el.getAttribute('aria-label'), el.labels?.[0]?.innerText];
      const local = url => Boolean(url && /^https?:/i.test(url) && new URL(url).origin === location.origin);
      const editable = el.isContentEditable || el.matches('textarea,input:not([type]),input:is([type=text],[type=email],[type=tel],[type=url],[type=number],[type=search],[type=password])');
      const submit = el.type === 'submit' || el.type === 'image';
      const search = Boolean(form && method === 'get' && local(destination) &&
        (el.matches('input[type=search],input[name=q],input[name=query]') || (submit && form.querySelector('input[type=search],input[name=q],input[name=query]'))) &&
        !form.querySelector('input[type=password],input[autocomplete=one-time-code],input[autocomplete^="cc-"],button[formaction],input[formaction],button[formmethod],input[formmethod]') &&
        !form.hasAttribute('onsubmit'));
      return {
        tag: el.tagName, label: [...fields, editable ? '' : text].join(' '), text: editable ? '' : text,
        href, destination, method, local: local(href), editable, submit, search,
        download: el.hasAttribute('download'), handler: Boolean(element.closest('[onclick]')),
        autoSubmit: el.matches('[oninput],[onchange],[onkeydown],[onkeyup]'),
        expandable: el.matches('summary,[role=tab],[aria-expanded]') && !href && !submit,
        site: location.href, index: Array.prototype.indexOf.call(document.querySelectorAll(el.tagName), el),
      };
    });
    meta.secret = sensitive.test(meta.label);
    const kind = classify(operation, body, meta);
    const version = createHash('sha256').update(JSON.stringify([operation, body.key, body.submit, meta])).digest('hex');
    return { effect: { kind, version }, handle };
  } catch (err) {
    await handle.dispose();
    throw err;
  }
}

module.exports = { inspectEffect };
