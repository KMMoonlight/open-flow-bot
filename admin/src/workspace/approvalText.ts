import type { Approval } from "@/types";

export const approvalStates: Record<string,string> = {
  pending:"待确认", allowed:"已批准", denied:"已拒绝", expired:"已到期", skipped:"已跳过", cancelled:"已取消", closed:"已结束",
};

export function approvalStatus(item: Approval, now: number) {
  return item.status === "pending" && !(Date.parse(item.expires_at) > now) ? "expired" : item.status;
}

export function canSubmitApproval(item: Approval) {
  return navigator.onLine && approvalStatus(item,Date.now()) === "pending";
}

export function approvalLabel(status: string, question: boolean) {
  if (question && status === "pending") return "待回答";
  if (question && status === "allowed") return "已回答";
  return approvalStates[status] ?? "已处理";
}

type Question = { question: string; options?: string[]; multi_select?: boolean };
export function clarification(action: unknown) {
  const data = (action ?? {}) as Question & { questions?: Question[]; allow_skip?: boolean };
  const items = Array.isArray(data.questions) && data.questions.length ? data.questions : [data];
  return {
    canSkip: data.allow_skip !== false,
    questions: items.map(q => ({
      question: typeof q?.question === "string" ? q.question : "请补充信息",
      multiple: q?.multi_select === true,
      options: Array.isArray(q?.options) ? q.options.filter(s=>typeof s === "string") : [],
    })),
  };
}

const fieldNames: Record<string,string> = {
  command:"命令", cwd:"运行目录", path:"路径", from:"来源", to:"目标", url:"网址", target:"目标",
  recipient:"接收人", recipients:"接收人", channel:"接收群", subject:"主题", action:"操作",
  body:"正文", text:"正文", content:"内容", attachments:"附件", scope:"范围",
  version:"内容版本", cost:"费用", cost_usd:"费用（美元）", amount:"金额", currency:"币种",
};
export function operationFields(action: unknown) {
  if (!action || typeof action !== "object") return [];
  return Object.entries(fieldNames).flatMap(([name, label]) => {
    if (!Object.hasOwn(action,name)) return [];
    const value = (action as Record<string,unknown>)[name];
    if (value == null || value === "") return [];
    return [{ key:name, name:label, text:typeof value === "string" ? value : JSON.stringify(value,null,2) }];
  });
}
