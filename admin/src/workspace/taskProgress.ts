import type { ExecutionDetail } from "@/api-types/ExecutionDetail";
import type { Message, Turn } from "@/types";
import { callsOf, type ToolCall, type toolHistory } from "./toolHistory";
import { toolName } from "./executionText";

type Context = Pick<Turn, "id" | "status" | "pause_requested" | "can_resume"> & Partial<Pick<Turn, "error">>;
type History = ReturnType<typeof toolHistory>;
const readOnly = new Set(["ask_user","read_file","list_dir","grep","glob","view_image","session_search",
  "tool_search","tool_describe","skills_list","skill_view","subagent_status","web_search","web_extract"]);
export const mayWrite = (call: ToolCall) => !readOnly.has(call.name || call.function?.name || "");

function pendingFile(call: ToolCall) {
  if (!["write_file","patch","send_file"].includes(call.name || call.function?.name || "")) return "";
  const args = call.arguments ?? call.function?.arguments;
  try {
    const data = typeof args === "string" ? JSON.parse(args) : args;
    if (typeof data?.path !== "string") return "";
    const name = data.path.split(/[\\/]/).at(-1).trim();
    return name.length <= 100 && !/[\r\n\u202a-\u202e\u2066-\u2069]/.test(name) ? name : "";
  } catch { return ""; }
}
const operation = (tool?: string | null) => {
  const label = toolName(tool ?? null);
  return !tool || tool === "other" || label === tool ? "处理请求" : label;
};

export function taskProgress(turn: Context, messages: Message[], history: History, info?: ExecutionDetail | null) {
  const parts = messages.filter(m => m.turn_id === turn.id);
  const last = parts.at(-1);
  const streaming = turn.status === "running" && last?.role === "assistant" && !!last.is_draft &&
    !!(last.draft_content || last.content)?.trim();
  const actual = info?.summary.id === turn.id ? info : null;
  const steps = actual?.steps ?? [];
  const done = steps.filter(s => s.kind === "tool.finished" && s.result === "ok").map(s => operation(s.tool));
  const completed = [...new Set(done)].slice(-3).join("、");
  const summary = actual?.summary.status === turn.status ? actual.summary : null;
  const active = summary?.action === "tool_started" ? summary.tool : null;
  const runningHelpers = actual?.participants.filter(p => p.status === "running" || p.status === "queued") ?? [];
  const writes = parts.flatMap(callsOf).filter(mayWrite);
  const awaiting = writes.filter(call => !history.pairs.has(call));
  const uncertain = awaiting.length > 0 ||
    (!!active && !readOnly.has(active)) || steps.some((s,i) => s.kind === "tool.started" &&
      !!s.tool && !readOnly.has(s.tool) && !steps.slice(i + 1).some(v => v.kind === "tool.finished" && v.tool === s.tool));
  const effects = uncertain || writes.length > 0 || steps.some(s => s.kind === "tool.finished" &&
    s.result === "ok" && !!s.tool && !readOnly.has(s.tool));
  const file = awaiting.length === 1 && !["running","queued","waiting_approval"].includes(turn.status)
    ? pendingFile(awaiting[0]) : "";
  const receipt = uncertain ? (file ? file+" · " : "")+"操作结果待核对" : "";
  const risk = effects || !!actual?.summary.incomplete;
  let current = "等待服务响应";
  let next = "准备生成";
  if (turn.status === "paused") {
    current = turn.can_resume ? "已暂停" : "进度待核对";
    next = turn.can_resume ? "" : "查看已有步骤，停止后可重新安排";
  } else if (turn.status === "interrupted") {
    current = "回复已中断";
    next = "";
  } else if (turn.status === "cancelled") {
    current = "已停止生成";
    next = "";
  } else if (turn.status === "failed") {
    const error = turn.error?.trim();
    const gateway = error?.match(/^provider error: model provider returned (5\d\d)\b/);
    current = gateway ? `模型服务异常（${gateway[1]}）` : error || "执行失败";
    next = "";
  } else if (turn.status === "completed") {
    current = "已完成";
    next = "在原对话查看结果";
  } else if (turn.status === "waiting_approval") {
    current = summary?.action === "question" ? "等你回答" : "等你确认";
    next = "处理后继续";
  } else if (turn.pause_requested || summary?.action === "pausing") {
    current = "正在收尾，等待当前操作结束";
    next = "保存进度后可继续";
  } else if (turn.status === "queued") {
    current = "已排队，等待开始";
    next = "前序任务完成后开始";
  } else if (streaming) {
    current = "正在回复";
    next = "持续输出中";
  } else if (active === "subagent") {
    current = runningHelpers.length === 1 ? `等待${runningHelpers[0].bot}返回结果` : "等待协作助手返回";
    next = "收到后继续";
  } else if (active) {
    current = "正在" + operation(active);
    next = "完成后继续";
  } else if (summary?.action === "tool_finished") {
    current = "正在整理结果";
    next = "整理中";
  }
  return { completed, current, next, receipt, effects, risk, uncertain, streaming };
}
export type ProgressFacts = ReturnType<typeof taskProgress>;
