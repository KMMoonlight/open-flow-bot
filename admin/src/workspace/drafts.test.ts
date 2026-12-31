import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { clearPrivateDrafts, draftStore } from "./drafts";

const profile = { device_id:"alice-browser", user: { id:"alice" } };
const sent = {
  requestId: "submitted", text: "原要求", deferred:false, instructionFor: "turn1", files: [],
};
beforeEach(() => {
  const entries = new Map<string,string>();
  vi.stubGlobal("localStorage", {
    get length(){ return entries.size; },
    key:(i:number)=>Array.from(entries.keys())[i] ?? null,
    getItem:(k:string)=>entries.get(k) ?? null,
    setItem:(k:string,v:string)=>entries.set(k,v),
    removeItem:(k:string)=>entries.delete(k),
  });
});
afterEach(() => { clearPrivateDrafts(); vi.unstubAllGlobals(); });
describe("local message draft", () => {
  it.each(["none", "low", "high", "max"])("restores %s reasoning for drafts and pending submissions", effort => {
    const selection = { choice: { provider: "custom", model: "deepseek-flash", effort } };
    const draft = { text: "未发内容", selection, pending: { ...sent, selection } };
    draftStore(profile, "home:bot1").write(draft);
    clearPrivateDrafts(false);
    expect(draftStore(profile, "home:bot1").read()).toEqual(draft);
  });
  it("restores selection, target and references in exactly the original device and chat", () => {
    const file = { id:"f1",name:"单据.csv", raw:"other metadata" };
    const store = draftStore(profile,"chat:c1");
    store.write({ text:"金额保留两位", choice:{ mode:"direct",turnId:"t1" }, files:[file],
      caret:{ start:2,end:4,direction:"backward" } });
    const next = draftStore(profile,"chat:c1").read();
    expect(next).toEqual({ text:"金额保留两位", choice:{ mode:"direct",turnId:"t1" },
      files:[{id:file.id,name:file.name}], caret:{start:2,end:4,direction:"backward"} });
    expect(draftStore(profile,"chat:c2").read()).toEqual({});
    expect(draftStore({ ...profile,device_id:"alice-phone" },"chat:c1").read()).toEqual({});
    expect(draftStore({ ...profile,user:{id:"bob"} },"chat:c1").read()).toEqual({});
    expect(draftStore(profile,"home:c1").read()).toEqual({});
  });
  it("merges late acknowledgements into the subsequent draft exactly once", () => {
    const tab = draftStore(profile,"chat:1");
    tab.write({ pending:sent });
    const again = draftStore(profile,"chat:1");
    again.patch({ text:"第二条" });
    tab.finish("previous");
    expect(again.read().pending).toEqual(sent);
    tab.finish(sent.requestId);
    expect(again.read()).toEqual({text:"第二条"});
    tab.finish(sent.requestId);
    expect(again.read()).toEqual({text:"第二条"});
  });
  it("clears personal drafts on logout and rejects late writes", () => {
    localStorage.setItem("theme","day");
    const tab = draftStore(profile,"chat:1");
    tab.write({ pending:sent }); draftStore(profile,"home:bot1").patch({text:"开始"});
    clearPrivateDrafts();
    expect(tab.read()).toEqual({});
    tab.attach({id:"id",name:"late.txt"});
    expect(draftStore(profile,"chat:1").read()).toEqual({});
    expect(draftStore(profile,"home:bot1").read()).toEqual({});
    expect(localStorage.length).toBe(1);
    expect(localStorage.getItem("theme")).toBe("day");
  });
  it("falls back to this window in private mode and tolerates a corrupt record", () => {
    vi.spyOn(localStorage,"getItem").mockReturnValue("{");
    vi.spyOn(localStorage,"setItem").mockImplementation(()=>{throw new Error("full");});
    const tab = draftStore(profile,"chat:1");
    expect(tab.read()).toEqual({});
    tab.patch({text:"离线输入"});
    expect(draftStore(profile,"chat:1").read().text).toBe("离线输入");
    tab.write({});
    expect(draftStore(profile,"chat:1").read()).toEqual({});
  });
  it("clears all drafts when storage reorders keys after each deletion", () => {
    for (const key of ["chat:1","chat:2","home:1","home:2"]) draftStore(profile,key).patch({text:"本机草稿"});
    localStorage.setItem("theme","day");
    const keyAt=localStorage.key.bind(localStorage);
    vi.spyOn(localStorage,"key").mockImplementation(i=>
      keyAt(localStorage.length%2===0?localStorage.length-1-i:i));
    clearPrivateDrafts();
    expect(localStorage.length).toBe(1);
    expect(localStorage.getItem("theme")).toBe("day");
  });
  it("ignores broken revision metadata and malformed submission and target types", () => {
    const tab = draftStore(profile,"chat:2");
    const mock = vi.spyOn(localStorage,"getItem");
    for (const malformed of [{edit:{path:"stale"}}, {choice:{mode:"direct",turnId:null}},
      {pending:{...sent,instructionFor:7}}, {caret:{start:8,end:4,direction:"forward"}}]) {
      mock.mockReturnValue(JSON.stringify(malformed));
      expect(tab.read()).toEqual({});
    }
  });
  it("keeps the visible edition and the exact file identity together after a reload", () => {
    const edit = { turn:"turn", conversation:"origin", key:"csv", path:"报价.csv",
      version:"a".repeat(64), signoff:null, edition:2, location:"B2" };
    const tab = draftStore(profile,"chat:editions");
    tab.patch({edit, text:"保留两位小数"});
    expect(draftStore(profile,"chat:editions").read().edit).toEqual(edit);
    tab.patch({edit:{...edit,edition:undefined}});
    expect(draftStore(profile,"chat:editions").read().edit?.version).toBe(edit.version);
    tab.patch({edit:{...edit,edition:0}});
    expect(draftStore(profile,"chat:editions").read()).toEqual({});
  });
  it("replaces in order at capacity and respects a removal during upload",()=>{
    const store=draftStore(profile,"chat:files");
    const files=Array.from({length:16},(_,i)=>({id:String(i),name:i+".txt"}));
    store.write({text:"请校对",files,choice:{mode:"direct",turnId:"a"}});
    const copy={id:"new",name:"新版.txt"};
    store.attach(copy,"3");
    expect(store.read().files).toEqual(files.map((f,i)=>i===3 ? copy : f));
    store.patch({files:files.slice(0,3)});
    store.attach(copy,"3");
    expect(store.read().files).toEqual(files.slice(0,3));
    store.attach(files[1],"0");
    expect(store.read()).toEqual({text:"请校对",files:files.slice(1,3),choice:{mode:"direct",turnId:"a"}});
  });
});
