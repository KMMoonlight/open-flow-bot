import { getLocale, tr } from "@/i18n";
import { useEffect, useRef, useState } from "react";
import { Square, Volume2 } from "lucide-react";
import { useAuth } from "@/auth";

let finishPlayback:(()=>void)|undefined;
export function Speak({text}:{text:string}){
  const {me}=useAuth();
  const [playing,toggle]=useState(false);
  const current=useRef<SpeechSynthesisUtterance|null>(null);
  useEffect(()=>()=>{
    if(current.current){current.current=null;finishPlayback=undefined;window.speechSynthesis.cancel();}
  },[]);
  if(!me?.capabilities?.includes("voice_playback")||!("speechSynthesis" in window)||!("SpeechSynthesisUtterance" in window))return null;
  function act(){
    finishPlayback?.();
    window.speechSynthesis.cancel();
    if(playing)return;
    const task=new SpeechSynthesisUtterance(text);
    task.lang=getLocale();current.current=task;
    const done=()=>{if(current.current===task){current.current=null;finishPlayback=undefined;toggle(false);}};
    finishPlayback=task.onend=task.onerror=done;
    toggle(true);
    try{window.speechSynthesis.speak(task);}catch{done();}
  }
  return <button type="button" className="ws-speak" aria-label={playing?tr("停止播报"):tr("播报回复")} title={playing?tr("停止播报"):tr("播报回复")} onClick={act}>
    {playing?<Square size={16} strokeWidth={1.5} fill="currentColor"/>:<Volume2 size={16} strokeWidth={1.5}/>}</button>;
}
