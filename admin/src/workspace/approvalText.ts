import { localizedLabels, tr } from "@/i18n";
import type { Approval } from "@/types";

export const approvalStates: Record<string,string> = localizedLabels({
  pending:"待确认", allowed:"已批准", denied:"已拒绝", expired:"已到期", skipped:"已跳过", cancelled:"已取消", closed:"已结束",
});

export function approvalStatus(item: Approval, now: number) {
  return item.status === "pending" && !(Date.parse(item.expires_at) > now) ? "expired" : item.status;
}

export function canSubmitApproval(item: Approval) {
  return navigator.onLine && approvalStatus(item,Date.now()) === "pending";
}

export function approvalLabel(status: string, question: boolean) {
  if (question && status === "pending") return tr("待回答");
  if (question && status === "allowed") return tr("已回答");
  return approvalStates[status] ?? tr("已处理");
}

export function conversationApprovalPath(conversation: string, turn: string, approval: string) {
  const query = new URLSearchParams({ turn, approval });
  return "/conversations/" + encodeURIComponent(conversation) + "?" + query;
}

type Question = { question: string; options?: string[]; multi_select?: boolean };
function decoded(value: unknown): unknown {
  if (typeof value !== "string") return value;
  try { return JSON.parse(value); } catch { return value; }
}

export function questionRecord(action: unknown, output: unknown) {
  const { questions } = clarification(decoded(action));
  const result = decoded(output);
  const answers = result && typeof result === "object" && "answers" in result ? result.answers
    : result && typeof result === "object" && "answer" in result ? [result.answer] : [];
  const values = Array.isArray(answers) ? answers : [answers];
  return questions.map(({ question }, index) => {
    const value = values[index];
    const answer = Array.isArray(value) ? value.join("；") : typeof value === "string" ? value : JSON.stringify(value);
    return { question, answer };
  });
}

export function clarification(action: unknown) {
  const data = (action ?? {}) as Question & { questions?: Question[]; allow_skip?: boolean };
  const items = Array.isArray(data.questions) && data.questions.length ? data.questions : [data];
  return {
    canSkip: data.allow_skip !== false,
    questions: items.map(q => ({
      question: typeof q?.question === "string" ? q.question : tr("请补充信息"),
      multiple: q?.multi_select === true,
      options: Array.isArray(q?.options) ? q.options.filter(s=>typeof s === "string") : [],
    })),
  };
}

const fieldNames: Record<string,string> = localizedLabels({
  matched_count:"匹配条数", data:"写入内容", substring:"匹配内容", selector:"网页控件", key:"按键", site:"站点", submit:"同时提交",
  operation:"操作类型", method:"方法", code:"代码",
  command:"命令", cwd:"运行目录", path:"路径", from:"来源", to:"目标", url:"网址", target:"目标",
  recipient:"接收人", recipients:"接收人", channel:"接收群", subject:"主题", action:"操作",
  body:"正文", text:"正文", content:"内容", attachments:"附件", scope:"范围",
  name:"名称", job_id:"计划编号", schedule:"执行时间", timezone:"时区", prompt:"运行指令", goal:"任务目标",
  max_retries:"最多重试次数", retry_backoff_seconds:"重试间隔（秒）", tasks:"委派内容", background:"后台运行", enabled:"启用计划", skills:"使用技能", catch_up_max:"最多补跑次数",
  version:"内容版本", cost:"费用", cost_usd:"费用（美元）", amount:"金额", currency:"币种",
});
const operations: Record<string, string> = localizedLabels({
  create: "创建并启用", resume: "启用计划", update: "修改计划", run: "立即运行一次", remove: "删除计划", pause: "暂停计划",
});

type OperationField = { key: string; name: string; text: string };

function fieldsFor(action: Record<string, unknown>, tool?: string): OperationField[] {
  return Object.entries(fieldNames).flatMap(([name, label]) => {
    if (!Object.hasOwn(action, name)) return [];
    const value = action[name];
    if (value == null || value === "" || (Array.isArray(value) && !value.length)) return [];
    const text = tool === "cronjob" && name === "action" && typeof value === "string" ? operations[value] ?? value
      : typeof value === "boolean" ? (value ? tr("是") : tr("否")) : typeof value === "string" ? value : JSON.stringify(value, null, 2);
    return [{ key: name, name: label, text }];
  });
}

export function operationFields(action: unknown, tool?: string): OperationField[] {
  if (!action || typeof action !== "object") return [];
  const args = action as Record<string, unknown>;
  if (tool==="manage_catalog" && args.action==="install" && args.package && typeof args.package==="object") {
    const m=args.package as Record<string,unknown>;
    return Object.entries({name:tr("安装技能"),source:tr("来源"),path:tr("目录"),version:tr("版本"),tools:tr("声明工具"),scripts:tr("脚本"),dependencies:tr("依赖清单"),files:tr("文件数")}).flatMap(([key,name])=>{
      const value=m[key];
      const text=Array.isArray(value)?value.join(tr("、")):String(value??"");
      return text?[{key,name,text:text==="local"?tr("对话附件"):text}]:[];
    });
  }
  const fields = fieldsFor(args, tool);
  if (tool === "process" && typeof args.id === "string") {
    fields.unshift({ key: "id", name: tr("进程编号"), text: args.id });
  }
  if (tool !== "cronjob" || !args.current_plan || typeof args.current_plan !== "object") return fields;
  const current = args.current_plan as Record<string, unknown>;
  const previous = fieldsFor(current).filter(({ key }) => {
    if (key === "enabled") return args.action === "update" || args.action === "run";
    if (key === "retry_backoff_seconds") return Boolean(current.max_retries);
    if (key === "max_retries" || key === "catch_up_max") return Boolean(current[key]);
    return true;
  }).map(field => ({
    key: "current_" + field.key,
    name: field.key === "name" ? tr("当前计划") : Object.hasOwn(args, field.key) ? tr("原") + field.name : field.name,
    text: field.text,
  }));
  return [
    ...fields.filter(field => field.key === "action"),
    ...previous,
    ...fields.filter(field => field.key !== "action" && field.key !== "job_id"),
  ];
}
