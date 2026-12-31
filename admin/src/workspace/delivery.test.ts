import { describe, expect, it } from "vitest";
import type { Approval, Message } from "@/types";
import { approvalLabel, approvalStatus, clarification, operationFields } from "./approvalText";
import { deliveryDraft, quoteReply, turnPayload } from "./delivery";
import { callsOf, toolHistory } from "./toolHistory";

describe("delivery choices", () => {
  it("keeps protected copy locations tied to the selected attachment as files are removed", () => {
    const copy = {id:"copy",copyLabel:"第 2 版副本 · B2"};
    expect(turnPayload("/review 调整", [{id:"a"}, copy], true)).toEqual({
      text:"附件 2 · 第 2 版副本 · B2\n调整", attachments:["a","copy"],require_review:true,
    });
    expect(turnPayload("调整", [copy]).text).toBe("附件 1 · 第 2 版副本 · B2\n调整");
    expect(turnPayload("调整", [{id:"a"}]).text).toBe("调整");
  });
  it("keeps ordinary work, references and quoted examples out of review", () => {
    for (const text of ["帮我检查一下", "做完给我看看", "发出去之前问我", "示例 /review 会议纪要",
                        "/reviews abc", "> /review 请改写", "/reviewer", "/review.md"]) {
      expect(turnPayload(text, [], true)).toEqual({ text, attachments:[] });
    }
    expect(turnPayload("/review 写邀请语", [], false)).toEqual({ text:"/review 写邀请语", attachments:[] });
  });
  it("uses one explicit request per message and keeps attachment IDs", () => {
    expect(deliveryDraft(" /review  ", true)).toEqual({ text:"", require_review:true });
    expect(turnPayload("/review\n  整理一下  ", [{id:"source"}], true))
      .toEqual({ text:"整理一下", require_review:true, attachments:["source"] });
    expect(turnPayload("/review", [{id:"source"}], true))
      .toEqual({ text:"请查看这些附件。", require_review:true, attachments:["source"] });
    expect(turnPayload("下一条",[],true)).not.toHaveProperty("require_review");
  });
  it("quotes every line and selects the right reply for edits", () => {
    const source="/review 示例\n\n@图表.csv";
    const quote="> /review 示例\n> \n> @图表.csv\n\n";
    expect(quoteReply(source,false,true)).toBe(quote);
    expect(quoteReply(source,true,false)).toBe(quote+"请修改这段内容，");
    expect(quoteReply(source,true,true)).toBe("请修改上一条回复，");
    expect(deliveryDraft(quote,true).require_review).toBe(false);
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
  it("keeps one folded record per call even when provider IDs repeat", () => {
    const rows=[message(1,"a","assistant"),message(2,"b","assistant"),message(3,"b","tool"),
      message(4,"a","tool"),message(5,"a","assistant"),message(6,"a","tool")];
    const { pairs, matched }=toolHistory(rows);
    expect([...matched]).toEqual([3,4,6]);
    expect([0,1,4].map(index=>pairs.get(callsOf(rows[index])[0])?.seq)).toEqual([4,3,6]);
  });
  it("keeps orphaned, earlier and legacy results readable", () => {
    const rows=[message(3,"a","tool"),message(4,"a","assistant"),message(5,"b","tool"),
      message(6,null,"assistant"),message(7,null,"tool")];
    const { pairs, matched }=toolHistory(rows);
    expect(pairs.size).toBe(0);
    expect(matched.size).toBe(0);
  });
});
