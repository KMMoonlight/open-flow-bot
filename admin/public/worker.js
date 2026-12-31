self.addEventListener("install", event => event.waitUntil(self.skipWaiting()));
self.addEventListener("activate", event => event.waitUntil(self.clients.claim()));
self.addEventListener("push", event => {
  event.waitUntil(self.registration.showNotification("Wency", {
    body: "有新的任务动态", timestamp: Date.now(), tag: "wency-activity", icon: "/icon-192.png",
  }));
});
self.addEventListener("notificationclick", event => {
  event.notification.close();
  event.waitUntil((async () => {
    const destination="/notifications/open/"+Math.floor(event.notification.timestamp/1000);
    const list = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
    const inbox = list.find(client => new URL(client.url).pathname === "/notifications");
    if (inbox) {
      const refreshed = await inbox.navigate(destination);
      if (refreshed) return refreshed.focus();
    }
    return self.clients.openWindow(destination);
  })());
});

const pending = async task => {
  const db = await new Promise((resolve,reject)=>{
    const open=indexedDB.open("wency-receive-v1",1);
    open.onupgradeneeded=()=>open.result.createObjectStore("pending",{keyPath:"id"});
    open.onsuccess=()=>resolve(open.result);
    open.onerror=()=>reject(open.error);
  });
  try {
    return await new Promise((resolve,reject)=>{
      const tx=db.transaction("pending","readwrite"), store=tx.objectStore("pending");
      let result;
      const all=store.getAll();
      all.onsuccess=()=>{
        const user=all.result.find(r=>r.id==="owner")?.user??null;
        const entries=[];
        for(const row of all.result)if(row.id!=="owner"){
          if(row.until<=Date.now())store.delete(row.id);
          else entries.push(row);
        }
        result=task({store,entries,user});
      };
      tx.oncomplete=()=>resolve(result);
      tx.onabort=()=>reject(tx.error);
    });
  } finally {db.close();}
};
async function receive(request){
  const go=path=>Response.redirect(new URL("/share"+path,self.location.origin).href,303);
  try {
    const data=await request.formData();
    const parts=["title","text","url"].map(k=>data.get(k)).filter(v=>typeof v==="string").map(s=>s.trim()).filter(Boolean);
    const text=[...new Set(parts)].join("\n");
    const files=data.getAll("files").filter(f=>typeof f!=="string"&&f.name);
    const size=files.reduce((n,f)=>n+f.size,0);
    if(!text&&!files.length)return go("");
    if(files.length>16||files.some(f=>f.size>50*1024*1024)||size>100*1024*1024||[...text].length>32000)return go("?retry=size");
    const id=crypto.randomUUID();
    const accepted=await pending(({store,entries,user})=>{
      if(entries.length>=8||entries.reduce((n,f)=>n+f.size,0)+size>150*1024*1024)return false;
      store.put({id,text,files,user,until:Date.now()+15*60000,size});
      return true;
    });
    return go(accepted?"#"+id:"?retry=storage");
  }catch{return go("?retry=storage");}
}
self.addEventListener("fetch",event=>{
  const {request}=event;
  const url=new URL(request.url);
  if(request.mode==="navigate"&&request.method==="POST"&&url.origin===self.location.origin&&url.pathname==="/share-target"){
    event.respondWith(receive(request));
  }
});
self.addEventListener("message",event=>{
  const client=event.source, message=event.data;
  if(!client?.url||new URL(client.url).origin!==self.location.origin||!message?.share)return;
  const {share,id,user}=message;
  if(share==="identity"){
    event.waitUntil(pending(({store,entries})=>{
      for(const item of entries)if(item.user&&item.user!==user)store.delete(item.id);
      store.put({id:"owner",user:user||null});
    }).catch(()=>{}));
    return;
  }
  if(!user||!id||!event.ports[0]||new URL(client.url).pathname!=="/share")return;
  event.waitUntil(pending(({store,entries})=>{
    const row=entries.find(r=>r.id===id);
    if(!row||row.user&&row.user!==user)return null;
    if(share==="preview"){
      if(!row.user)store.put({...row,user});
      return {text:row.text,files:row.files.map(f=>({name:f.name,size:f.size})),until:row.until};
    }
    if(share==="consume"&&row.user===user){
      store.delete(id);
      return {text:row.text,files:row.files};
    }
    if(share==="discard"&&row.user===user)store.delete(id);
    return null;
  }).then(value=>event.ports[0].postMessage(value)).catch(()=>event.ports[0].postMessage(null)));
});
