import { expect, it } from "vitest";
import { conversationApprovalPath, operationFields, questionRecord } from "./approvalText";

it("links to the exact decision within a conversation turn", () => {
  expect(conversationApprovalPath("a/b", "turn1", "ask&2")).toBe("/conversations/a%2Fb?turn=turn1&approval=ask%262");
});

it("reads single and multiple answers in original question order", () => {
  expect(questionRecord('{"question":"收件人？"}', '{"answer":"项目成员"}')).toEqual([
    { question: "收件人？", answer: "项目成员" },
  ]);
  const action = { questions: [{ question: "渠道？", multi_select: true }, { question: "时间？" }] };
  expect(questionRecord(action, { answers: [["邮件", "群聊"], "周一"] })).toEqual([
    { question: "渠道？", answer: "邮件；群聊" },
    { question: "时间？", answer: "周一" },
  ]);
  expect(questionRecord(action, '{"skipped":true}').every(item => !item.answer)).toBe(true);
});

const plan = {
  name: "日报", schedule: "every 2h", prompt: "整理进展", enabled: false,
  max_retries: 0, retry_backoff_seconds: 60, catch_up_max: 0,
};

it("leads with the action and keeps inactive retry details out of the summary", () => {
  const fields = operationFields({ action: "resume", job_id: "id", current_plan: plan }, "cronjob");
  expect(fields.map(field => field.text)).toEqual(["启用计划", "日报", "every 2h", "整理进展"]);
});

it("shows both schedules and a change that disables retries", () => {
  const fields = operationFields({
    action: "update", schedule: "every 3h", max_retries: 0, current_plan: { ...plan, max_retries: 3 },
  }, "cronjob");
  expect(fields.map(field => [field.name, field.text])).toEqual(expect.arrayContaining([
    ["原执行时间", "every 2h"], ["执行时间", "every 3h"], ["原最多重试次数", "3"], ["最多重试次数", "0"],
  ]));
});

it("ignores a forged job snapshot on other tools", () => {
  expect(operationFields({ current_plan: plan, goal: "核对" }, "subagent").map(f => f.text)).toEqual(["核对"]);
});

it("shows the reviewed skill and its bundled files in the installation approval", () => {
  const fields = operationFields({
    action: "install", items: [{ kind: "skill", id: "file:opaque" }],
    package: { name: "brief", source: "local", version: "2", tools: ["read_file"], files: 3,
      scripts: ["scripts/render.py"], dependencies: ["requirements.txt"] },
  }, "manage_catalog");
  expect(fields.map(field => field.text)).toEqual([
    "brief", "对话附件", "2", "read_file", "scripts/render.py", "requirements.txt", "3",
  ]);
});

it("keeps the target and effect visible in confirmation summaries", () => {
  expect(operationFields({ action:"write",id:"p1",data:"yes" },"process").map(f=>f.text)).toEqual(["p1","yes","write"]);
  expect(operationFields({ action:"remove",substring:"旧地址",matched_count:3 },"memory").map(f=>f.text)).toEqual(["3","旧地址","remove"]);
  expect(operationFields({ action:"press",key:"Enter",selector:"#send" },"browser").map(f=>f.text)).toEqual(["#send","Enter","press"]);
});
