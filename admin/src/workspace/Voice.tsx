import { useEffect, useRef, useState } from "react";
import { Camera, Mic, Square, Volume2 } from "lucide-react";
import { useAuth } from "@/auth";

interface Recognizer {
  start():void;stop():void;abort():void;lang:string;continuous:boolean;interimResults:boolean;
  onresult:((e:{results:ArrayLike<ArrayLike<{transcript:string}>>})=>void)|null;
  onend:(()=>void)|null;
  onerror:(()=>void)|null;
}
type SpeechEngine=new()=>Recognizer;
function recognition(){
  const w=window as Window & {SpeechRecognition?:SpeechEngine;webkitSpeechRecognition?:SpeechEngine};
  return w.SpeechRecognition??w.webkitSpeechRecognition;
}

export function useVoiceDraft(text:string,onChange:(s:string)=>void){
  const current=useRef<Recognizer|null>(null);
  const [listening,setListening]=useState(false);
  const [note,setNote]=useState("");
  const [preview,show]=useState("");
  const [last,setLast]=useState<{before:string;after:string}>();
  const {me}=useAuth();
  const enabled=!!me?.capabilities?.includes("voice_input");
  const camera=!!me?.capabilities?.includes("camera_capture");
  useEffect(()=>()=>{
    const old=current.current;current.current=null;
    old?.abort();
  },[]);
  useEffect(()=>{
    if(!listening)return;
    const rec=current.current;
    const id=window.setTimeout(()=>{
      if(rec && current.current===rec)try{rec.stop();}catch{rec.abort();}
    },120_000);
    return ()=>window.clearTimeout(id);
  },[listening]);
  function cancel(){
    const old=current.current;current.current=null;
    old?.abort();setListening(false);show("");setNote("");
  }
  function start(){
    if(current.current||!enabled)return;
    const Engine=recognition();setNote("");setLast(undefined);
    if(!Engine){setNote("当前使用文字输入，可切换到支持语音识别的浏览器。");return;}
    try{
      const rec=new Engine();
      let transcript="";
      current.current=rec;
      rec.lang="zh-CN";rec.continuous=true;rec.interimResults=true;
      rec.onresult=e=>{
        if(current.current!==rec)return;
        transcript=Array.from(e.results).map(r=>r[0]?.transcript??"").join("").trim();
        show(transcript);
      };
      rec.onerror=()=>{
        if(current.current!==rec)return;
        cancel();
        setNote("语音输入已结束，可继续输入文字或在浏览器设置中开启麦克风。");
      };
      rec.onend=()=>{
        if(current.current!==rec)return;
        current.current=null;setListening(false);show("");
        if(transcript){
          const after=text+(text&&!text.endsWith("\n")?"\n":"")+transcript;
          setLast({before:text,after});onChange(after);
        }else setNote("录音已结束，可再次录制或输入文字。");
      };
      setListening(true);rec.start();
    }catch{
      cancel();setNote("当前使用文字输入，可在浏览器设置中核对麦克风。");
    }
  }
  function stop(){try{current.current?.stop();}catch{cancel();}}
  const undo=last&&last.after===text;
  const panel=listening||note||undo?<div className="up-voice">
    {listening?<><span role="status">{preview||"正在听写…"}</span>
      <button type="button" className="up-link" onClick={cancel}>删除录音</button></>:
     undo?<button type="button" className="up-link" onClick={()=>{onChange(last.before);setLast(undefined);}}>删除转写</button>:
       <span role="status">{note}</span>}
  </div>:null;
  return {enabled,camera,listening,start,stop,panel};
}

export function CaptureButtons({voice,disabled,camera,attach,visible}:{
  voice:ReturnType<typeof useVoiceDraft>;disabled:boolean;camera:boolean;visible:boolean;attach:(file:File)=>void;
}){
  const photo=useRef<HTMLInputElement>(null);
  return <>
    {camera&&voice.camera&&<>
      <input ref={photo} type="file" hidden accept="image/*" capture="environment" aria-label="照片附件"
        onChange={e=>{const f=e.target.files?.[0];e.target.value="";if(f)attach(f);}}/>
      {visible && <button type="button" aria-label="拍照" title="拍照" disabled={disabled||voice.listening}
        onClick={()=>photo.current?.click()}><Camera size={18} strokeWidth={1.5}/>拍照</button>}
    </>}
    {visible&&voice.enabled&&<button type="button" disabled={disabled&&!voice.listening}
      aria-label={voice.listening?"停止录音":"语音输入"} title={voice.listening?"停止录音":"语音输入"}
      onClick={voice.listening?voice.stop:voice.start}>{voice.listening?<Square size={16} strokeWidth={1.5} fill="currentColor"/>:<Mic size={18} strokeWidth={1.5}/>}语音</button>}
  </>;
}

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
    task.lang="zh-CN";current.current=task;
    const done=()=>{if(current.current===task){current.current=null;finishPlayback=undefined;toggle(false);}};
    finishPlayback=task.onend=task.onerror=done;
    toggle(true);
    try{window.speechSynthesis.speak(task);}catch{done();}
  }
  return <button type="button" className="ws-speak" aria-label={playing?"停止播报":"播报回复"} title={playing?"停止播报":"播报回复"} onClick={act}>
    {playing?<Square size={16} strokeWidth={1.5} fill="currentColor"/>:<Volume2 size={16} strokeWidth={1.5}/>}</button>;
}
