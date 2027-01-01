import { localizedLabels, tr } from "@/i18n";
import { useEffect, useRef, useState } from "react";
import { Globe2, RefreshCw, X, ZoomIn, ZoomOut } from "lucide-react";
import { api, errorMessage, formatDate } from "@/api";
import { useAuth } from "@/auth";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Button, ErrorBanner } from "@/components/ui";
import type { BrowserView } from "@/api-types/BrowserView";
import type { BrowserOperation } from "@/api-types/BrowserOperation";
import type { BrowserLogin } from "@/api-types/BrowserLogin";
import type { Turn } from "@/types";
import { RetainPage,SavedPlaces } from "./BrowserPlaces";
import {invalidate} from "@/hooks";
import { useAction } from "./useAction";
import { duplicateLabels } from "./duplicateLabels";
import { useWorkspace } from "./WorkspaceContext";

type Access = { ticket: string; site: string };
const stages: Record<string,string> = localizedLabels({
  missing:"等待任务打开浏览器", bot:"助手操作中", manual:"由你控制", occupied:"另一台设备正在操作",
  paused:"已暂停，可重新接管", expired:"授权已到期，可重新连接", review:"等待交还", released:"已交还给助手",
  closed:"浏览器已关闭", large:"页面较大，可刷新预览", connecting:"正在连接", waiting:"等待当前操作结束",
});

export function BrowserPanel({ turn,close,refresh,resume,enabled }: {
  turn: Turn; close: () => void; refresh: () => void; resume: () => Promise<void>; enabled: boolean;
}) {
  const { token,me } = useAuth();
  const [place,retain]=useState<Partial<BrowserOperation>>({});
  const allowPlaces=me?.capabilities?.includes("browser_places")&&me.capabilities.includes("project_sharing");
  const path = "/v1/turns/"+turn.id;
  const [view,setView] = useState<BrowserView>();
  const [error,setError] = useState("");
  const [busy,setBusy] = useState(false);
  const [remember,setRemember] = useState(false);
  const [originalSize,setOriginalSize] = useState(false);
  const text = useRef<HTMLInputElement>(null);
  const access = useRef<Access | null>(null);
  const lock = useRef(false);
  const pending = useRef(false);
  const [epoch,connect] = useState(0);
  const method = (operation: string,params?: Partial<BrowserOperation>) =>
    api.post<BrowserView>(path+"/browser",token!,{ operation,...access.current,...params });
  const role = view?.role ?? (enabled ? "connecting" : "paused");
  const manual = role==="manual";
  useEffect(()=>{
    let done = false;
    let timer: number;
    const request = (operation: string,data?: Access) => api.post<BrowserView>(path+"/browser",token!,{operation,...data});
    async function poll(grant: Access | null) {
      if (done || grant!==access.current) return;
      if (lock.current || document.hidden || !navigator.onLine) {
        timer=window.setTimeout(()=>void poll(grant),500);
        return;
      }
      try {
        if (!grant) {
          const v=await request("view");
          if (done || grant!==access.current) return;
          setRemember(false);retain({});
          setView(v);
          if (!v.ticket || !v.site) return;
          grant={ticket:v.ticket,site:v.site};
          access.current=grant;
        }
        const next=await request("frame",grant);
        if (done || grant!==access.current) return;
        if (!lock.current) setView(next);
        if (!["bot","manual","review","paused"].includes(next.role)) return;
        timer=window.setTimeout(()=>void poll(grant),1100);
      }catch (e) {
        if (!done && grant===access.current && !lock.current) { setView(undefined); setError(errorMessage(e)); }
      }
    }
    function leave() {
      const last=access.current;
      access.current=null;
      if (last) void request("leave",last).catch(()=>{});
    }
    function off() {
      leave();
      setView(undefined);
      setError(tr("连接已暂停，联网后可重新连接"));
      if (text.current) text.current.value="";
    }
    if (enabled) void poll(null);
    window.addEventListener("offline",off);
    window.addEventListener("pagehide",leave);
    return ()=>{
      done=true;
      window.clearTimeout(timer);
      window.removeEventListener("offline",off);
      window.removeEventListener("pagehide",leave);
      leave();
    };
  },[path,token,epoch,enabled]);

  async function act(op: string,params?: Partial<BrowserOperation>) {
    if (lock.current) return;
    setError(""); lock.current=true; setBusy(true);
    const grant=access.current;
    if (op==="take"){setRemember(false);retain({});}
    try {
      if (op==="take" && turn.status!=="paused") {
        const t=await api.post<Turn>(path+"/pause",token!);
        let status=t.status;
        for (let i=0;status!=="paused" && i<80;i++) {
          if (!["running","queued"].includes(status) || !access.current) throw new Error(tr("任务状态已更新，请刷新预览"));
          await new Promise(resolve=>setTimeout(resolve,250));
          status=(await api.get<Turn>(path,token!)).status;
          if (i%12===11) await method("frame");
        }
        refresh();
        if (!access.current) return;
        if (status!=="paused") throw new Error(tr("等待当前操作结束后可再次接管"));
      }
      const result=await method(op,params);
      if (access.current!==grant) return;
      if (result.role==="form") {setError(tr("完成当前站点的登录流程后可交还"));return;}
      if(op==="clear"||result.role==="released")invalidate("browser");
      if (result.role==="released") {
        access.current=null;
        setView(result);
        refresh();
        return;
      }
      if (result.role==="manual") {
        const frame=await method("frame");
        if (access.current===grant) setView(frame);
      } else setView(result);
      if (op==="clear") { access.current=null;refresh(); }
    }catch(e){
      setError(errorMessage(e)); setView(undefined);refresh();
    }finally{ lock.current=false;setBusy(false); }
  }
  async function proceed(){
    if (pending.current) return;
    pending.current=true;
    try {await resume();close();} finally {pending.current=false;}
  }
  return <aside className="ws-side up-browser" aria-label={tr("浏览器预览")}>
    <header className="up-row"><Globe2 size={16} strokeWidth={1.5}/><strong>{tr("浏览器")}</strong>
      <button type="button" className="ws-icon" aria-label={tr("收起浏览器")} onClick={close}><X size={16} strokeWidth={1.5}/></button>
    </header>
    <div className="up-stack">
      <strong>{view?.site}</strong>
      {view?.account&&<span>{tr("{0} · 到期 {1}", view.account, formatDate(view.expires_at!))}</span>}
      <div className="up-row up-spread">
        <span className="up-tag" role="status">{busy && turn.status!=="paused" ? stages.waiting : stages[role]}</span>
        {view?.at && <time className="up-meta">{formatDate(view.at)}</time>}
        {view?.image && view.width && <button type="button" className="up-link" onClick={()=>setOriginalSize(value=>!value)}>
          {originalSize ? <><ZoomOut size={16} strokeWidth={1.5}/>{tr("适应宽度")}</> : <><ZoomIn size={16} strokeWidth={1.5}/>{tr("原始大小")}</>}
        </button>}
      </div>
      {error && <ErrorBanner message={error} />}
      {enabled && (!view || ["missing","occupied","expired","large"].includes(role)) &&
        <div><Button icon={RefreshCw} disabled={busy} onClick={()=>{setError("");connect(v=>v+1);}}>{tr("重新连接")}</Button></div>}
      {view?.image && view.width && view.height && <div className="up-viewport">
        <button className="up-live" type="button" disabled={!manual || busy}
          style={{width:originalSize ? view.width : "100%"}}
          onClick={e=>{
            if (!e.detail) { text.current?.focus(); return; }
            const box=e.currentTarget.getBoundingClientRect();
            const x=Math.floor((e.clientX-box.left)*view.width!/box.width);
            const y=Math.floor((e.clientY-box.top)*view.height!/box.height);
            if (x>=0 && x<view.width! && y>=0 && y<view.height!) void act("click",{x,y});
          }}>
          <img alt={tr("当前浏览器页面")} src={"data:image/jpeg;base64,"+view.image} draggable={false} />
        </button>
      </div>}
      {enabled && ["bot","paused"].includes(role) && <div><Button variant="primary" loading={busy} onClick={()=>act("take")}>{tr("接管浏览器")}</Button></div>}
      {manual && <>
        <form autoComplete="off" className="up-row" onSubmit={e=>{
          e.preventDefault();const value=text.current?.value;if(!value||busy)return;
          text.current!.value="";void act("type",{text:value});
        }}>
          <input className="input up-grow" type="password" ref={text} maxLength={2048} autoComplete="off" spellCheck={false}
            aria-label={tr("输入到当前网页")} placeholder={tr("输入到当前网页")} />
          <Button disabled={busy} type="submit">{tr("输入")}</Button>
        </form>
        <div className="up-row">
          {["Tab","Enter","Backspace","Escape"].map(key=><Button key={key} size="sm" disabled={busy} onClick={()=>act("press",{key})}>{key}</Button>)}
          <Button size="sm" disabled={busy} onClick={()=>act("scroll",{y:-520})}>{tr("向上")}</Button>
          <Button size="sm" disabled={busy} onClick={()=>act("scroll",{y:520})}>{tr("向下")}</Button>
        </div>
        <div><Button variant="primary" loading={busy} onClick={()=>act("prepare")}>{tr("准备交还")}</Button></div>
      </>}
      {role==="review" && <>
        {view?.site?.startsWith("https://") && <label className="up-check"><input type="checkbox" checked={remember} onChange={e=>{setRemember(e.target.checked);retain({});}} />
          {allowPlaces?tr("保留站点登录"):tr("在此对话保留站点登录，最长 24 小时")}</label>}
        {allowPlaces&&remember&&<RetainPage value={place} onChange={retain}/>}
        <div className="up-row">
          <Button disabled={busy} onClick={()=>act("take")}>{tr("继续操作")}</Button>
          <Button variant="primary" loading={busy} disabled={!!place.member&&!place.account?.trim()} onClick={()=>act("release",{remember,...place})}>{tr("交还给助手")}</Button>
        </div>
      </>}
      {role==="released" && <><p>{view?.remembered?tr("已保存此站点登录"):tr("本次登录随当前浏览器会话结束")}</p>
        <div><Button variant="primary" onClick={()=>void proceed()}>{tr("继续当前任务")}</Button></div></>}
      {turn.status==="paused" && role!=="closed" && role!=="occupied" && <div>
        <button className="up-link" type="button" disabled={busy} onClick={()=>act("clear")}>{tr("关闭会话并清除登录")}</button></div>}
    </div>
  </aside>;
}
export function BrowserLogins(){
  const { conversations } = useWorkspace();
  const { token }=useAuth();
  const list=useAsync(signal=>api.get<BrowserLogin[]>("/v1/browser/logins",token!,undefined,signal),[token]);
  const { run,busy,error }=useAction(list.reload);
  const titles = new Map(conversations.map(chat => [chat.id, chat.title]));
  const logins = (list.data ?? []).map(login => ({
    ...login, title: titles.get(login.conversation_id) || tr("对话"),
  }));
  const duplicates = duplicateLabels(logins.map(login => login.title));
  useDocumentTitle(tr("服务与凭证"));
  return <div className="up-page">
    <h2>{tr("浏览器登录")}</h2>
    {(error||list.error) && <ErrorBanner message={(error||list.error)!} />}
    <SavedPlaces/>
    {list.data?.length===0 && <p className="up-meta ws-browser-empty">{tr("暂无对话登录记录")}</p>}
    {logins.map(v=><div key={v.conversation_id} className="up-card">
      <strong>{v.site}</strong>
      <small title={v.conversation_id}>
        {v.title}{duplicates.has(v.title) && " · " + v.conversation_id.slice(-8)} · {tr("到期 {0}", formatDate(v.expires_at))}
      </small>
      <div><Button disabled={busy} onClick={()=>run(()=>api.delete("/v1/browser/logins/"+encodeURIComponent(v.conversation_id),token!))}>{tr("清除登录")}</Button></div>
    </div>)}
  </div>;
}
