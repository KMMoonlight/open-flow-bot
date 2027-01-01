import { describe, expect, it } from "vitest";
import type { Approval, Message } from "@/types";
import { approvalLabel, approvalStatus, clarification, operationFields } from "./approvalText";
import { operationOutcome, resumeCommandPattern, versionDraft, turnPayload } from "./delivery";
import { callsOf, toolHistory } from "./toolHistory";

describe("delivery choices", () => {
  it("accepts only the advertised file recovery replies in both languages", () => {
    for (const text of ["核对文件", "check file", " Check File "]) {
      expect(operationOutcome(text, true)).toBe("check");
      expect(operationOutcome(text, false)).toBeUndefined();
    }
    for (const text of ["已生效", "applied"]) expect(operationOutcome(text, false)).toBe("applied");
    for (const text of ["未生效", "missing"]) expect(operationOutcome(text, false)).toBe("missing");
    for (const text of ["missing data", "not applied", "核对文件后继续", ""]) {
      expect(operationOutcome(text, true)).toBeUndefined();
    }
  });

  it("only treats standalone requests as resume commands", () => {
    for (const text of ["继续", "请继续。", "继续吧", "继续执行！", "继续任务", "接着说", "请继续写吧"])
      expect(text).toMatch(resumeCommandPattern);
    for (const text of ["继续？", "不要继续", "继续整理报告", "接着说说原因", "继续\n检查时间", "/side 继续", "/review 继续"])
      expect(text).not.toMatch(resumeCommandPattern);
  });

  it("keeps protected copy locations tied to the selected attachment as files are removed", () => {
    const copy = {id:"copy",copyLabel:"第 2 版副本 · B2"};
    expect(turnPayload("/review 调整", [{id:"a"}, copy])).toEqual({
      text:"附件 2 · 第 2 版副本 · B2\n/review 调整", attachments:["a","copy"],
    });
    expect(turnPayload("调整", [copy]).text).toBe("附件 1 · 第 2 版副本 · B2\n调整");
    expect(turnPayload("调整", [{id:"a"}]).text).toBe("调整");
    expect(turnPayload("/plan 整理", [copy]).text).toBe("/plan 整理\n附件 1 · 第 2 版副本 · B2");
  });
  it("keeps ordinary work, references and quoted examples out of review", () => {
    for (const text of ["帮我检查一下", "做完给我看看", "发出去之前问我", "示例 /review 会议纪要",
                        "/review", "/review 写邀请语", "/review\n整理一下", "/reviews abc",
                        "> /review 请改写", "/reviewer", "/review.md"]) {
      expect(turnPayload(text, [])).toEqual({ text, attachments:[] });
    }
  });
  it("preserves the request body for a retry of an older pending sign-off", () => {
    expect(turnPayload("/review\n  整理一下  ", [{id:"source"}], true))
      .toEqual({ text:"整理一下", require_review:true, attachments:["source"] });
    expect(turnPayload("/review", [{id:"source"}], true))
      .toEqual({ text:"请查看这些附件。", require_review:true, attachments:["source"] });
    expect(turnPayload("下一条",[])).not.toHaveProperty("require_review");
  });
  it("quotes every line and selects the right reply for edits", () => {
    const source="/review 示例\n\n@图表.csv";
    const quote="> /review 示例\n> \n> @图表.csv\n\n";
    expect(versionDraft(source)).toBe(quote+"请修改这段内容，");
    expect(turnPayload(quote,[]).text).toBe(quote.trim());
  });
});

describe("decisions", () => {
  it("expires exactly at the deadline and preserves completed receipts", () => {
    const request={ expires_at:"2026-01-01T00:00:00Z", status:"pending" } as Approval;
    const end=Date.parse(request.expires_at);
    expect(approvalStatus(request,end-1)).toBe("pending");
    expect(approvalStatus(request,end)).toBe("expired");
    expect(approvalStatus({...request,expires_at:"invalid"},end)).toBe("expired");
    expect(approvalStatus({...request,status:"allowed"},end)).toBe("allowed");
    expect(approvalLabel("allowed",true)).toBe("已回答");
    expect(approvalLabel("allowed",false)).toBe("已批准");
  });
  it("preserves independent questions and the skip policy", () => {
    expect(clarification({allow_skip:false,questions:[
      {question:"时段",options:["早上","下午"]},{question:"日期",multi_select:true,options:[1,"周五"]},
    ]})).toEqual({canSkip:false,questions:[
      {question:"时段",options:["早上","下午"],multiple:false},{question:"日期",options:["周五"],multiple:true},
    ]});
  });
  it("presents the actual recipient, version, text, files and cost including zero", () => {
    const fields=operationFields({ recipient:"群 A",version:"3",text:"这次的通知",attachments:["表格"],cost:0,extra:"metadata" });
    expect(fields.map(field=>field.text)).toEqual(["群 A","这次的通知",JSON.stringify(["表格"],null,2),"3","0"]);
    expect(operationFields(null)).toEqual([]);
  });
});

function message(seq:number, turn_id:string|null, role:string):Message {
  return { seq, role, turn_id, id:String(seq), conversation_id:"chat", is_draft:false,
    draft_content:null, content:"", reasoning:null, created_at:"2026-01-01T00:00:00Z",attachments:[],
    tool_calls:role==="assistant" ? [{ id:"same",name:"write_file" }] : null,
    tool_call_id:role==="tool" ? "same" : null };
}
describe("tool receipts", () => {
  it("places files sent during tool calls at the final response of the same finished turn", () => {
    const file = { id:"one", name:"a.txt", mime:"text/plain", size:1, sha256:"abc" };
    const sent = { ...message(1,"a","assistant"), attachments:[file] };
    const answer = { ...message(5,"a","assistant"), tool_calls:null, content:"已整理" };
    const rows = [sent, message(2,"a","tool"), { ...message(3,"b","assistant"), attachments:[file] },
      { ...message(4,"a","user"), attachments:[file] }, answer];
    const result = toolHistory(rows,"b");
    expect(result.sent.get("a")).toEqual({ target:answer, files:[file] });
    expect(result.sent.has("b")).toBe(false);
    expect(sent.attachments).toEqual([file]);
    expect(answer.attachments).toEqual([]);
  });
  it("follows the last visible process in the active turn until the turn ends", () => {
    const first = { ...message(1,"a","assistant"), reasoning:[{text:"查找"}] };
    const receipt = message(2,"a","tool");
    const next = { ...message(3,"a","assistant"), reasoning:[{thinking:"复核"}] };
    const draft = { ...message(5,"a","assistant"), is_draft:true, draft_content:"答复", tool_calls:null };
    expect(toolHistory([first],"a").latest).toEqual(["查找"]);
    const history = toolHistory([first,receipt],"a");
    expect(history.latest).toBe(history.groups.get(callsOf(first)[0]));
    const rows = [first,receipt,next,{...message(4,"a","tool"),approval:{id:"q",status:"allowed"}},draft];
    expect(toolHistory(rows,"a").latest).toEqual(["复核"]);
    expect(toolHistory(rows,"b").latest).toBeUndefined();
    expect(toolHistory(rows).latest).toBeUndefined();
  });
  it("keeps one folded record per call even when provider IDs repeat", () => {
    const rows=[message(1,"a","assistant"),message(2,"b","assistant"),message(3,"b","tool"),
      message(4,"a","tool"),message(5,"a","assistant"),message(6,"a","tool")];
    const { pairs, matched, groups }=toolHistory(rows);
    expect([...matched]).toEqual([3,4,6]);
    expect([0,1,4].map(index=>pairs.get(callsOf(rows[index])[0])?.seq)).toEqual([4,3,6]);
    expect([...groups.keys()]).toEqual(rows.flatMap(callsOf));
  });
  it("groups consecutive calls across hidden receipts and stops at visible assistant content", () => {
    const rows=[
      message(1,"a","assistant"),message(2,"a","tool"),
      {...message(3,"a","assistant"),reasoning:[{type:"redacted_thinking"}]},message(4,"a","tool"),
      {...message(5,"a","assistant"),reasoning:[{thinking:"复核"}]},message(6,"a","tool"),
      {...message(7,"a","assistant"),content:"开始汇总"},message(8,"a","tool"),
      {...message(9,"a","assistant"),is_draft:true,draft_content:"整理中"},
    ];
    const [first,second,third,fourth,fifth]=rows.flatMap(callsOf);
    const { groups, latest }=toolHistory(rows,"a");
    expect(groups.get(first)).toEqual([first,second]);
    expect(latest).toBe(groups.get(fourth));
    expect(groups.has(second)).toBe(false);
    for (const call of [third,fourth,fifth]) expect(groups.get(call)).toEqual([call]);
  });
  it.each(["allowed","denied"])("preserves call order across approvals (%s) and answered questions", (status) => {
    const calls=["read_file","execute_code","read_file","ask_user","read_file"].map((name,i)=>({name,id:String(i)}));
    const rows=[{...message(1,"a","assistant"),tool_calls:calls}, ...calls.map((call,i)=>({
      ...message(i+2,"a","tool"),tool_call_id:call.id,
      approval:i%2 ? {id:call.id,status:i===1?status:"allowed"} : undefined,
    })).reverse()];
    const { groups, pairs }=toolHistory(rows);
    expect([...groups.values()]).toEqual([calls.slice(0,3),[calls[3]],[calls[4]]]);
    expect([...toolHistory(rows,"a").groups.values()]).toEqual(calls.map(call=>[call]));
    expect(pairs.get(calls[1])?.approval?.status).toBe(status);
    expect(pairs.get(calls[3])?.approval?.status).toBe("allowed");
  });
  it("folds reasoning, receipts and approvals in order through the final answer only after the turn ends", () => {
    const first = {...message(1,"a","assistant"),reasoning:[{text:"查找"}]};
    const second = {...message(3,"a","assistant"),reasoning:[{thinking:"核对"}]};
    const answer = {...message(5,"a","assistant"),reasoning:[{text:"整理"}],content:"结果",tool_calls:null};
    const rows = [first,message(2,"a","tool"),second,
      {...message(4,"a","tool"),approval:{id:"p",status:"allowed"}},answer];
    const [read,write] = rows.flatMap(callsOf);
    expect([...toolHistory(rows,"a").groups.values()]).toEqual([["查找"],[read],["核对"],[write],["整理"]]);
    const {groups} = toolHistory(rows,"b");
    expect(groups.size).toBe(1);
    expect(groups.get(first)).toEqual(["查找",read,"核对",write,"整理"]);
  });
  it("keeps pending decisions, intervening text and separate turns outside a finished group", () => {
    const rows = [message(1,"a","assistant"),message(2,"a","tool"),
      {...message(3,"a","assistant"),reasoning:[{text:"检查"}],content:"进展"},
      {...message(4,"a","tool"),approval:{id:"p",status:"pending"}},
      {...message(5,"a","assistant"),reasoning:[{type:"redacted_thinking",text:"隐藏"}]},
      {...message(6,"b","assistant"),reasoning:[{text:"新任务"}],tool_calls:null}];
    const [first,pending,last] = rows.flatMap(callsOf);
    expect([...toolHistory(rows).groups.values()]).toEqual([[first,"检查"],[pending],[last],["新任务"]]);
  });
  it("keeps visible results, attachments, user and system messages between groups", () => {
    const file={id:"file",name:"a.txt",mime:"text/plain",size:1,sha256:"abc"};
    for (const boundary of [
      {...message(2,"a","tool"),tool_call_id:"orphan"},
      {...message(2,"a","tool"),attachments:[file]},
      {...message(2,"a","assistant"),attachments:[file],tool_calls:null},
      message(2,"a","user"),message(2,"a","system"),
    ]) {
      const rows=[message(1,"a","assistant"),boundary,message(3,"a","assistant")];
      expect(toolHistory(rows).groups.size).toBe(2);
    }
  });
  it("keeps orphaned, earlier and legacy results readable", () => {
    const rows=[message(3,"a","tool"),message(4,"a","assistant"),message(5,"b","tool"),
      message(6,null,"assistant"),message(7,null,"tool")];
    const { pairs, matched }=toolHistory(rows);
    expect(pairs.size).toBe(0);
    expect(matched.size).toBe(0);
  });
});
