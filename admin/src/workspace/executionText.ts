import { getLocale, localizedLabels, tr } from "@/i18n";
import type { ExecutionSummary } from "@/api-types/ExecutionSummary";

export const originNames: Record<string, string> = localizedLabels({
  interactive: "对话", job: "定时任务", webhook: "外部触发", heartbeat: "定期检查",
  subagent: "子代理", openai_api: "接口调用",
});
export const statusNames: Record<string, string> = localizedLabels({
  queued: "排队中", running: "进行中", waiting_approval: "待我处理", completed: "已完成",
  cancelled: "已停止", failed: "失败", interrupted: "已中断", paused: "已暂停",
});
export const resultNames: Record<string, string> = localizedLabels({
  ok: "成功", unknown: "结果待核对", error: "出错", blocked: "已拦截", denied: "已拒绝",
  pending: "待处理", allowed: "已允许", skipped: "已跳过", cancelled: "已取消", expired: "已过期",
});
export const eventNames: Record<string, string> = localizedLabels({
  "turn.started": "开始执行", "turn.resumed": "恢复执行", "turn.waiting_approval": "等待确认",
  "turn.pause_requested": "请求暂停", "turn.paused": "暂停执行",
  "turn.completed": "执行完成", "turn.failed": "执行失败", "turn.cancelled": "停止执行",
  "turn.interrupted": "执行中断", "tool.started": "调用工具", "tool.finished": "工具返回",
  "message.draft": "开始生成回复", "approval.requested": "请求确认", "approval.decided": "已处理确认",
});
const toolNames: Record<string, string> = localizedLabels({
  read_file: "读取文件", write_file: "写入文件", patch: "修改文件", shell: "运行命令",
  ask_user: "向你提问", subagent: "分配子任务", bot_message: "助手讨论", web_search: "搜索网页", other: "其他工具",
  delete_file: "删除文件", move_file: "移动文件", make_dir: "创建目录", send_file: "发送文件",
  process: "管理进程", execute_code: "执行代码", browser: "操作浏览器", web_extract: "读取网页",
  view_image: "查看图片", vision_analyze: "分析图片", image_generate: "生成图片",
  video_analyze: "分析视频", video_generate: "生成视频", list_dir: "查看目录",
  session_search: "搜索会话", grep: "搜索内容", glob: "查找文件",
  skills_list: "查看技能列表", skill_view: "查看技能", skill_manage: "管理技能",
  manage_connections: "管理连接", manage_catalog: "管理目录", cronjob: "管理定时任务",
  subagent_status: "查询子任务", memory: "管理记忆", complete_plan_step: "记录计划进度", revise_plan: "调整执行计划", todo: "管理任务清单", goal: "更新目标",
  read_tool_result: "读取工具回执", tool_search: "搜索工具", tool_describe: "查看工具信息", tool_call: "调用工具",
});

export function mcpIdentity(tool: string) {
  const match = /^mcp__([a-f0-9]{32})__([a-zA-Z0-9_]+)$/.exec(tool);
  return match ? { server: match[1], name: match[2] } : null;
}

export function toolName(tool: string | null) {
  const mcp = tool && mcpIdentity(tool);
  if (mcp) return tr("调用 MCP 工具「{0}」", mcp.name);
  return tool ? (Object.hasOwn(toolNames, tool) ? toolNames[tool] : tool) : tr("工具");
}

export function nextAction(item: ExecutionSummary) {
  switch (item.action) {
    case "pausing": return tr("等待当前操作结束");
    case "approval": return tr("等待你确认 {0} 项操作", item.pending_approvals);
    case "question": return tr("等待你回答提问");
    case "tool_started": return item.tool === "memory" ? "" : tr("已开始{0}", toolName(item.tool));
    case "tool_finished": return item.tool === "memory" ? "" : tr("{0}已返回结果", toolName(item.tool));
    case "model": return tr("正在生成回复");
    case "sending": return tr("等待模型确认收到补充");
    default: return "";
  }
}
export function linkText(item: ExecutionSummary) {
  switch (item.action) {
    case "question": return tr("去回答");
    case "paused": return tr("返回任务");
    case "approval": return tr("去确认");
    case "completed": return tr("查看结果");
    case "interrupted": return tr("查看进度");
    default: return tr("回到对话");
  }
}
export function live(item: ExecutionSummary) {
  return ["queued", "running", "waiting_approval", "paused"].includes(item.status);
}
export function elapsed(item: ExecutionSummary, now: number) {
  if (!item.started_at) return item.status === "queued" ? tr("待开始") : tr("耗时待补充");
  const end = item.finished_at ? Date.parse(item.finished_at) : live(item) ? now : NaN;
  const seconds = Math.floor((end - Date.parse(item.started_at)) / 1000);
  if (!Number.isFinite(seconds) || seconds < 0) return tr("耗时待补充");
  if (seconds < 60) return seconds + tr(" 秒");
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? minutes + tr(" 分 ") + seconds % 60 + tr(" 秒") : Math.floor(minutes / 60) + tr(" 小时 ") + minutes % 60 + tr(" 分");
}
export function stamp(value: string | null, withDate = true) {
  if (!value || !Number.isFinite(Date.parse(value))) return tr("无记录");
  return new Date(value).toLocaleString(getLocale(), {
    ...(withDate && { year: "numeric", month: "2-digit", day: "2-digit" }),
    hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false,
  });
}
export function price(usd: number | null) {
  if (usd === null) return tr("待结算");
  if (usd > 0 && usd < 0.000001) return "< $0.000001";
  return "$" + usd.toFixed(6).replace(/0{1,4}$/, "");
}
