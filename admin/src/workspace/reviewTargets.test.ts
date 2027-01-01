import { describe, expect, it } from "vitest";
import type { Message } from "@/types";
import { sourceLines, lineRange, cellName, orderedOutputs, revisionFeedback, versionMessage, attachmentFiles, replyFiles, workspaceFiles, feedbackSummary } from "./reviewTargets";

describe("versioned feedback",()=>{
  it("keeps sent files in upload order even when the text mentions another file first",()=>{
    const message={content:"看第二张表.csv",attachments:[
      {id:"a",name:"第一张表.csv",size:11},{id:"b",name:"第二张表.csv",size:22},
    ]} as Message;
    expect(attachmentFiles(message).map(f=>f.key)).toEqual(["file-a","file-b"]);
    expect(replyFiles(message).map(f=>f.key)).toEqual(["file-b","file-a"]);
  });
  it("lists every attachment once with its real file id, including audio and PDF",()=>{
    const message={attachments:[
      {id:"1",name:"release.ts",mime:"text/plain",size:13},
      {id:"2",name:"intro.pdf",mime:"application/pdf",size:28},
      {id:"3",name:"clip.wav",mime:"audio/wav",size:32},
    ]} as Message;
    message.outputs = [{ key:"file-1",path:"release.ts",kind:"attachment",size:13 }];
    expect(replyFiles({...message,content:"release.ts"}).map(f=>f.key)).toEqual(["file-1","file-2","file-3"]);
  });
  it("lists usable workspace files and deleted diffs without originals or protected entries",()=>{
    const files = ["added","modified","deleted","unchanged","modified"].map((kind,i)=>({
      key:"change-"+i, kind, path:i+".md", size:i, can_download:i!==2 && i!==4, can_diff:i===2,
    }));
    expect(workspaceFiles({ files } as Parameters<typeof workspaceFiles>[0]).map(f=>f.key))
      .toEqual(["change-0","change-1","change-2"]);
  });
  it("maps unified hunks to their actual source files, including added and removed lines",()=>{
    const rows=sourceLines("--- a\n+++ b\n@@ -41,2 +40,3 @@\n before\n-old\n+new\n+extra\n@@ -103 +104 @@\n-a\n+b",true);
    expect(rows.map(row=>row.number)).toEqual([0,0,0,40,42,41,42,0,103,104]);
    expect(rows[4].old).toBe(true);
    expect(lineRange(42,41,true)).toBe("变更前第 41–42 行");
    expect(lineRange(41,41)).toBe("第 41 行");
    expect(sourceLines("a\nb",false)[1].number).toBe(2);
  });
  it("counts header rows and uses spreadsheet column names",()=>{
    expect([0,25,26,27,51,52,199].map(n=>cellName(0,n))).toEqual(["A2","Z2","AA2","AB2","AZ2","BA2","GR2"]);
    const target={turn:"a",conversation:"b",path:"表.csv",version:"1234567890abcdef",signoff:null,key:"change-1",location:cellName(2,1)};
    expect(revisionFeedback(target,"更新金额")).toBe("表.csv · 版本 1234567890ab · B4\n更新金额");
  });
  it("shows a readable target but preserves the original version and free-form feedback",()=>{
    expect(feedbackSummary("表.csv · 版本 1234567890ab · B4\n更新金额\n重新校对")).toEqual({
      location:"表.csv · B4",version:"1234567890ab",text:"更新金额\n重新校对",
    });
    expect(feedbackSummary("表.csv · 版本 2\n第二段")?.text).toBe("表.csv · 版本 2\n第二段");
    expect(feedbackSummary(null)).toBeNull();
  });
  it("ranks files without changing snapshot keys or the original order",()=>{
    const files=["readme.md","result.csv","chart.png"].map((path,i)=>({path,kind:"added",key:"change-"+i,size:i}));
    expect(orderedOutputs(files,"请查看 chart.png")[0].key).toBe("change-2");
    expect(orderedOutputs(files,"文件见下方")[0].key).toBe("change-1");
    expect(files[0].key).toBe("change-0");
  });
  it("keeps the newest usable result through a failure, without copying its checks or files forward",()=>{
    const base={conversation_id:"revision",delivery:null,feedback:null,more:false,attachments:[],outputs:null,truncated:false};
    const source:Message={seq:1,id:"old",created_at:"",turn_id:"old",conversation_id:"first",role:"assistant",
      draft_content:null,is_draft:false,tool_calls:null,tool_call_id:null,reasoning:null,
      content:"first",outputs:[{path:"first.txt",size:1,kind:"added",key:"change-0"}],revisions:[
        {...base,turn_id:"second",status:"completed",text:"second"},
        {...base,turn_id:"third",status:"failed",text:null},
      ]};
    const latest=versionMessage(source,null);
    expect(latest.message.turn_id).toBe("second");
    expect(latest.message.outputs).toBeUndefined();
    expect(latest.last?.status).toBe("failed");
    expect(versionMessage(source,"old").message).toBe(source);
  });
});
