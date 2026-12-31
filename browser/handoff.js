'use strict';
const { randomUUID, createHash } = require('node:crypto');
const idle = Math.max(5, Math.min(60, Number(process.env.BROWSER_HANDOFF_IDLE_SECONDS) || 20))*1000;
const limit = 10*60_000;
const sensitiveFields = [
  'input[type="password" i]', 'input[autocomplete~="one-time-code" i]',
  'input[autocomplete~="current-password" i]', 'input[autocomplete~="new-password" i]',
  'input[name="otp" i]', 'input[name="totp" i]',
].join(',');
const digest = value => createHash('sha256').update(value).digest('hex');
const site = page => {
  const url = new URL(page.url());
  return ['http:','https:'].includes(url.protocol) ? url.origin : '';
};
function reset(session) {
  session.grants?.clear();
  session.hold = { phase:'paused' };
}
function check(session,page) {
  const now=Date.now();
  session.grants ??= new Map();
  for (const [key,g] of session.grants) {
    if (now>=g.until || g.origin!==site(page)) session.grants.delete(key);
  }
  if (session.hold?.view && !session.grants.has(session.hold.view)) reset(session);
}
function reply(session,page,role,extra={}) {
  const v=page.viewportSize();
  return { role, site:site(page), width:v.width, height:v.height, at:new Date().toISOString(), ...extra };
}
function grant(session,page,body) {
  let view=session.grants.get(body.ticket);
  if (!view || view.device!==body.device || view.task!==body.task) return null;
  view.until=Math.min(view.limit,Date.now()+idle);
  return view;
}
async function clean(page) {
  const frames=page.frames();
  const results=await Promise.all(frames.map(frame =>
    frame.locator('input,textarea,[contenteditable=true]').evaluateAll(
      (inputs,selector) => !inputs.some(el => el.matches(selector) ||
        (!['button','submit','hidden','radio','checkbox'].includes(el.type) &&
         (el.isContentEditable ? el.innerText : el.value))),
      sensitiveFields
    ).catch(()=>false)));
  return frames.length>0 && results.every(Boolean) && frames.every(f=>!f.isDetached());
}
function locationForUser(page) {
  const url=new URL(page.url());
  const safe=url.origin+url.pathname;
  return safe.length<=512 ? safe : null;
}
async function summary(page) {
  if (!await clean(page)) return null;
  const count=await page.locator('a:visible,button:visible').count();
  return { count, url:digest(page.url()) };
}
async function control(session,page,body) {
  session.lastUsed=Date.now();
  if (!session.owner || session.owner!==body.owner || session.task!==body.task || !body.device) return { role:'missing' };
  check(session,page);
  if (session.place && (session.place.id!==body.place || session.place.site!==site(page) ||
        session.place.until<=Date.now())) return {role:'missing'};
  if (!site(page)) return reply(session,page,'paused');
  const op=body.operation;
  if (op==='view') {
    if (session.hold?.view) return reply(session,page,'occupied');
    if (session.grants.size>=12) session.grants.delete(session.grants.keys().next().value);
    const ticket=randomUUID();
    const until=Date.now()+idle;
    session.grants.set(ticket,{device:body.device,task:body.task,origin:site(page),until,limit:Date.now()+limit});
    return reply(session,page,session.hold?'paused':'bot',{ticket,until});
  }
  const auth=grant(session,page,body);
  if (!auth) return reply(session,page,session.hold?.view?'occupied':'expired');
  const owns=session.hold?.view===body.ticket;
  if (session.hold?.view && !owns) return reply(session,page,'occupied');
  if (op==='authorize') return reply(session,page,body.site===auth.origin?'authorized':'expired');
  if (op==='take') {
    if (body.site!==auth.origin) return reply(session,page,'expired');
    session.private=true;
    session.consoleLogs.length=session.dialogs.length=0;
    session.dialogOnce=null;
    for (const ticket of session.grants.keys()) if (ticket!==body.ticket) session.grants.delete(ticket);
    session.hold={view:body.ticket,phase:'manual'};
    return reply(session,page,'manual',{until:auth.until});
  }
  if (op==='leave') {
    if (owns) reset(session);
    session.grants.delete(body.ticket);
    return reply(session,page,session.hold?'paused':'bot');
  }
  if (op==='frame') {
    if (session.hold&&!owns) return reply(session,page,'paused');
    if (session.hold?.phase==='review') return reply(session,page,'review',{page:locationForUser(page),count:session.hold.count,until:auth.until});
    const bytes=await page.screenshot({type:'jpeg',quality:70,timeout:5000,scale:'css',
      maskColor:'#A0ACBF',mask:page.frames().map(frame=>frame.locator(sensitiveFields))});
    check(session,page);
    if (!session.grants.has(body.ticket)) return reply(session,page,'expired');
    if (bytes.length>2*1024*1024) return reply(session,page,'large');
    return reply(session,page,owns?'manual':'bot',{image:bytes.toString('base64'),until:auth.until});
  }
  if (!owns) return reply(session,page,'paused');
  if (op==='prepare' && session.hold.phase==='manual') {
    const fresh=await summary(page);
    if (!fresh) return reply(session,page,'form');
    if (auth.origin!==site(page)) { reset(session); return reply(session,page,'expired'); }
    session.hold={...session.hold,...fresh,phase:'review'};
    return reply(session,page,'review',{page:locationForUser(page),count:fresh.count,until:auth.until});
  }
  if (op==='release' && session.hold.phase==='review') {
    const fresh=await summary(page);
    if (!fresh || auth.origin!==site(page) || session.hold.url!==fresh.url ||
        session.hold.count!==fresh.count || body.site!==auth.origin) {
      reset(session); return reply(session,page,'expired');
    }
    const cookies=body.remember && auth.origin.startsWith('https://') ?
      (await session.context.cookies([auth.origin])).filter(c=>c.secure && c.httpOnly &&
        c.domain===new URL(auth.origin).hostname && c.value.length<=4096).slice(0,30) : [];
    if (Date.now()>=auth.until || auth.origin!==site(page)) {
      reset(session); return reply(session,page,'expired');
    }
    session.hold=null;session.grants.clear();
    session.returnSite=auth.origin;
    session.place=body.next && cookies.length ? {id:body.next,site:auth.origin,until:Math.min(
      Date.now()+Math.min(24,body.hours||24)*3600000,...cookies.filter(c=>c.expires>0).map(c=>1000*c.expires)
    )} : null;
    return reply(session,page,'released',{page:locationForUser(page),count:fresh.count,cookies});
  }
  if (session.hold.phase!=='manual') return reply(session,page,'review');
  const v=page.viewportSize();
  if (op==='click' && Number.isInteger(body.x) && Number.isInteger(body.y) &&
      body.x>=0 && body.x<v.width && body.y>=0 && body.y<v.height) {
    await page.mouse.click(body.x,body.y);
  } else if (op==='type' && typeof body.text==='string' && body.text.length<=2048) {
    await page.keyboard.insertText(body.text);
  } else if (op==='press' && ['Enter','Tab','Shift+Tab','Backspace','Escape','Delete','ArrowLeft','ArrowRight','ArrowUp','ArrowDown','Space'].includes(body.key)){
    await page.keyboard.press(body.key);
  } else if (op==='scroll' && Number.isInteger(body.y) && Math.abs(body.y)<=1600){
    await page.mouse.wheel(0,body.y);
  } else { return reply(session,page,'invalid'); }
  await page.waitForTimeout(80);
  check(session,page);
  return reply(session,page,session.hold?.view===body.ticket?'manual':'expired',{until:auth.until});
}
module.exports={control,check,site};
