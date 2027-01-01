import { tr } from "@/i18n";
import { PRODUCT_NAME } from "@/brand";
import { desktop, notificationKey } from "@/desktop/bridge";
import { useEffect, useState } from "react";
import { api, formatDate } from "@/api";
import { useAuth } from "@/auth";
import type { WebPushView } from "@/api-types/WebPushView";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Input, Toggle } from "@/components/ui";
import { useTaskPopups } from "./taskNotices";
import { useAction } from "./useAction";
import { useProgressRefresh } from "./useProgressRefresh";

const url="/v1/web-push";
async function registration(){
  if (!("serviceWorker" in navigator)) return;
  const registered=await navigator.serviceWorker.getRegistration("/");
  if (registered?.active) return registered;
}
function Settings({data,token,reload}:{data:WebPushView;token:string;reload:()=>void}){
  const {busy,error,run}=useAction(reload);
  const sub=data.subscription;
  const [quiet,toggle]=useState(!!sub?.quiet_from);
  const [from,setFrom]=useState(sub?.quiet_from??"22:00");
  const [to,setTo]=useState(sub?.quiet_to??"08:00");
  const [note,setNote]=useState("");
  const supported=window.isSecureContext&&"Notification" in window&&"PushManager" in window&&"serviceWorker" in navigator;
  const permitted=supported&&Notification.permission==="granted";
  const zone=sub?.timezone??Intl.DateTimeFormat().resolvedOptions().timeZone??"UTC";
  const save=async(action:string,endpoint?:string)=>{
    const result=await api.post<WebPushView>(url,token,{action,endpoint,revision:sub?.revision??null,
      quiet_from:quiet?from:null,quiet_to:quiet?to:null,timezone:zone});
    return result;
  };
  async function enable(){
    setNote("");
    if(!data.application_key)return;
    const granted=await Notification.requestPermission().catch(()=>"denied");
    if(granted!=="granted")return;
    const reg=await registration();
    if(!reg){setNote(tr("通知服务正在准备，可刷新后重试。"));return;}
    const current=await reg.pushManager.getSubscription();
    const next=current??await reg.pushManager.subscribe({userVisibleOnly:true,applicationServerKey:data.application_key})
      .catch(()=>null);
    if(!next){setNote(tr("推送连接失败，请重试。"));return;}
    try{await save("enable",next.endpoint);}catch(err){
      if(!current)await next.unsubscribe().catch(()=>{});
      throw err;
    }
  }
  async function disable(){
    await save("disable");
    const reg=await registration().catch(()=>undefined);
    const subscription=await reg?.pushManager.getSubscription().catch(()=>null);
    await subscription?.unsubscribe().catch(()=>{});
  }
  return <div className="up-stack">
    <div className="up-row up-spread">
      <strong>{sub&&permitted?tr("已订阅浏览器推送"):tr("浏览器推送")}</strong>
      {sub?<Button type="button" disabled={busy} onClick={()=>run(disable)}>{tr("取消订阅")}</Button>:
        supported&&data.application_key&&<Button type="button" disabled={busy||Notification.permission==="denied"} onClick={()=>run(enable)}>{tr("开启浏览器推送")}</Button>}
    </div>
    {note&&<p role="status">{note}</p>}
    {error&&<ErrorBanner message={error}/>}
    {sub&&data.application_key&&<>
      <label className="up-check"><input type="checkbox" checked={quiet} onChange={e=>toggle(e.target.checked)}/>{tr("本机免打扰 · {0}", zone)}</label>
      {quiet&&<div className="up-grid">
        <label className="up-field">{tr("开始时间")}<Input type="time" value={from} onChange={e=>setFrom(e.target.value)}/></label>
        <label className="up-field">{tr("结束时间")}<Input type="time" value={to} onChange={e=>setTo(e.target.value)}/></label>
      </div>}
      <div className="up-row">
        <Button type="button" disabled={busy||(quiet&&(!from||!to||from===to))} onClick={()=>run(()=>save("quiet"))}>{tr("保存免打扰设置")}</Button>
        {sub.last_attempt && (sub.last_status === "accepted" ?
          <details className="up-meta"><summary>{tr("通知详情")}</summary>
            {tr("推送服务已接收")} · {formatDate(sub.last_attempt)}
          </details> : <small>{tr("待重连")} · {formatDate(sub.last_attempt)}</small>)}
      </div>
    </>}
  </div>;
}
function Panel(){
  const {token}=useAuth();
  const info=useAsync(signal=>api.get<WebPushView>(url,token!,undefined,signal),[token]);
  useProgressRefresh(info.reload,info.loading,0);
  return <div className="up-page py-2">
    {info.loading&&!info.data&&<p role="status">{tr("正在读取通知设置…")}</p>}
    {info.error&&<ErrorBanner message={info.error} onRetry={info.reload}/>}
    {info.data&&<Settings key={info.data.subscription?.revision??"off"} token={token!} data={info.data} reload={info.reload}/>}
  </div>;
}
function DesktopAlerts() {
  const { me } = useAuth();
  const key = notificationKey(me!.user.id);
  const [enabled, setEnabled] = useState(() => localStorage.getItem(key) === "on");
  const { busy, run, error } = useAction();
  async function toggle() {
    if (!enabled && !await desktop?.enableNotifications()) {
      throw new Error(tr("可在 macOS 系统设置中允许 {0} 发送通知", PRODUCT_NAME));
    }
    localStorage.setItem(key, enabled ? "off" : "on");
    setEnabled(!enabled);
  }
  return <div className="up-page py-2">
    <div className="up-row up-spread">
      <span>{tr("{0} 在后台运行时提醒我", PRODUCT_NAME)}</span>
      <Button type="button" loading={busy} onClick={() => run(toggle)}>{enabled ? tr("关闭桌面通知") : tr("开启桌面通知")}</Button>
    </div>
    {error && <ErrorBanner message={error} />}
  </div>;
}

function WebPush(){
  const [online,setOnline]=useState(navigator.onLine);
  useEffect(()=>{
    const update=()=>setOnline(navigator.onLine);
    window.addEventListener("online",update);window.addEventListener("offline",update);
    return ()=>{window.removeEventListener("online",update);window.removeEventListener("offline",update);};
  },[]);
  if(desktop)return <DesktopAlerts />;
  if(!online)return <p className="up-meta" role="status">{tr("设备离线，联网后将更新通知。")}</p>;
  return <Panel/>;
}

export function NotificationSettings() {
  const { me } = useAuth();
  const { enabled, setEnabled } = useTaskPopups(me!.user.id);
  const [error, setError] = useState(false);
  const canPush = desktop || me?.capabilities.some(c => c === "web_push" || c === "push_history");
  function toggle(next: boolean) {
    try {
      setEnabled(next);
      setError(false);
    } catch {
      setError(true);
    }
  }
  return <section aria-labelledby="popup-title" className="border-b border-hairline px-4 py-3">
    <div className="flex items-center justify-between gap-4">
      <div>
        <h2 id="popup-title" className="text-base font-semibold text-ink">{tr("任务通知")}</h2>
        <p className="mt-1 text-[13px] text-ink-muted">{tr("本机右上角提醒任务结果、审批和追问。")}</p>
      </div>
      <Toggle checked={enabled} onChange={toggle} ariaLabel={tr("任务通知")} />
    </div>
    {error && <ErrorBanner message={tr("本机未能保存通知设置，请重试。")} />}
    {canPush && <WebPush />}
  </section>;
}
