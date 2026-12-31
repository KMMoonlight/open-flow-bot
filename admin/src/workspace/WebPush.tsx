import { useEffect, useState } from "react";
import { api, formatDate } from "@/api";
import { useAuth } from "@/auth";
import type { WebPushView } from "@/api-types/WebPushView";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Input } from "@/components/ui";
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
    if(granted!=="granted"){setNote("当前使用站内通知，可在浏览器设置中开启通知权限。");return;}
    const reg=await registration();
    if(!reg){setNote("通知服务正在准备，可刷新后重试。");return;}
    const current=await reg.pushManager.getSubscription();
    const next=current??await reg.pushManager.subscribe({userVisibleOnly:true,applicationServerKey:data.application_key})
      .catch(()=>null);
    if(!next){setNote("已保留站内通知，可重新连接浏览器推送。");return;}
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
      <strong>{sub&&permitted?"已订阅浏览器推送":"站内通知"}</strong>
      {sub?<Button disabled={busy} onClick={()=>run(disable)}>取消订阅</Button>:
        supported&&data.application_key&&<Button disabled={busy} onClick={()=>run(enable)}>开启浏览器推送</Button>}
    </div>
    <small>锁屏显示「有新的任务动态」，进入工作空间查看详情。</small>
    {!supported?<small>可将工作空间添加到主屏幕，在支持推送的浏览器中开启。</small>:
      !data.application_key&&<small>管理员配置推送服务后可开启。</small>}
    {(note||(sub&&supported&&!permitted))&&<p role="status">{note||"在浏览器设置中允许通知，即可接收本机推送。"}</p>}
    {error&&<ErrorBanner message={error}/>}
    {sub&&data.application_key&&<>
      <label className="up-check"><input type="checkbox" checked={quiet} onChange={e=>toggle(e.target.checked)}/>本机免打扰 · {zone}</label>
      {quiet&&<div className="up-grid">
        <label className="up-field">开始时间<Input type="time" value={from} onChange={e=>setFrom(e.target.value)}/></label>
        <label className="up-field">结束时间<Input type="time" value={to} onChange={e=>setTo(e.target.value)}/></label>
      </div>}
      <div className="up-row">
        <Button disabled={busy||(quiet&&(!from||!to||from===to))} onClick={()=>run(()=>save("quiet"))}>保存免打扰设置</Button>
        {sub.last_attempt && <small>{formatDate(sub.last_attempt)} · {sub.last_status==="accepted"?"推送服务已接收":"待重连"}</small>}
      </div>
    </>}
  </div>;
}
function Panel(){
  const {token}=useAuth();
  const info=useAsync(signal=>api.get<WebPushView>(url,token!,undefined,signal),[token]);
  useProgressRefresh(info.reload,info.loading,0);
  return <div className="up-page up-card mb-3">
    {info.loading&&!info.data&&<p role="status">正在读取通知设置…</p>}
    {info.error&&<ErrorBanner message={info.error} onRetry={info.reload}/>}
    {info.data&&<Settings key={info.data.subscription?.revision??"off"} token={token!} data={info.data} reload={info.reload}/>}
  </div>;
}
export function WebPush({expanded}:{expanded:boolean}){
  const [online,setOnline]=useState(navigator.onLine);
  useEffect(()=>{
    const update=()=>setOnline(navigator.onLine);
    window.addEventListener("online",update);window.addEventListener("offline",update);
    return ()=>{window.removeEventListener("online",update);window.removeEventListener("offline",update);};
  },[]);
  if(document.documentElement.dataset.app!=="workspace")return null;
  if(!online)return <p className="up-meta" role="status">设备离线，联网后将更新通知。</p>;
  return <div id="device-notifications" hidden={!expanded}>{expanded&&<Panel/>}</div>;
}
