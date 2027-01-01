import { tr } from "@/i18n";
import type { ExecutionDetail } from "@/api-types/ExecutionDetail";
import type { Message, Turn } from "@/types";
import { callsOf, type ToolCall, type toolHistory } from "./toolHistory";
import { toolName } from "./executionText";

type Context = Pick<Turn, "id" | "status" | "pause_requested" | "can_resume"> & Partial<Pick<Turn, "error">>;
type History = ReturnType<typeof toolHistory>;
const readOnly = new Set(["ask_user","read_tool_result","read_file","list_dir","grep","glob","view_image","session_search",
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
  return !tool || tool === "other" || tool === "memory" || label === tool ? tr("处理请求") : label;
};

export function taskProgress(turn: Context, messages: Message[], history: History, info?: ExecutionDetail | null) {
  const parts = messages.filter(m => m.turn_id === turn.id);
  const last = parts.at(-1);
  const streaming = turn.status === "running" && last?.role === "assistant" && !!last.is_draft &&
    !!(last.draft_content || last.content)?.trim();
  const actual = info?.summary.id === turn.id ? info : null;
  const steps = actual?.steps ?? [];
  const done = steps.filter(s => s.kind === "tool.finished" && s.result === "ok" && s.tool !== "memory").map(s => operation(s.tool));
  const completed = [...new Set(done)].slice(-3).join(tr("、"));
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
  const receipt = uncertain ? (file ? file+" · " : "")+tr("操作结果待核对") : "";
  const risk = effects || !!actual?.summary.incomplete;
  let current = tr("等待服务响应");
  if (turn.status === "paused") {
    current = turn.can_resume ? tr("已暂停") : tr("进度待核对");
  } else if (turn.status === "interrupted") {
    current = tr("回复已中断");
  } else if (turn.status === "cancelled") {
    current = tr("已停止生成");
  } else if (turn.status === "failed") {
    const error = turn.error?.trim();
    const gateway = error?.match(/^provider error: model provider returned (5\d\d)\b/);
    current = error === "daily token budget exceeded" ? tr("今日预算已用完，可调整预算或次日继续")
      : gateway ? tr("模型服务异常（{0}）", gateway[1]) : error || tr("执行失败");
  } else if (turn.status === "completed") {
    current = tr("已完成");
  } else if (turn.status === "waiting_approval") {
    current = summary?.action === "question" ? tr("等你回答") : tr("等你确认");
  } else if (turn.pause_requested || summary?.action === "pausing") {
    current = tr("正在收尾，等待当前操作结束");
  } else if (turn.status === "queued") {
    current = tr("已排队，等待开始");
  } else if (streaming) {
    current = tr("正在回复");
  } else if (active === "bot_message") {
    current = tr("助手正在讨论");
  } else if (active === "subagent") {
    current = runningHelpers.length === 1 ? tr("等待{0}返回结果", runningHelpers[0].bot) : tr("等待协作助手返回");
  } else if (active) {
    current = tr("正在") + operation(active);
  } else if (summary?.action === "tool_finished") {
    current = tr("正在整理结果");
  }
  return { completed, current, receipt, effects, risk, uncertain, streaming };
}
export type ProgressFacts = ReturnType<typeof taskProgress>;
