import type { ExecutionSummary } from "@/api-types/ExecutionSummary";

export const executionFilters = [
  ["all", "全部"], ["active", "进行中"], ["attention", "待我处理"], ["review", "待验收"], ["ended", "已结束"],
] as const;

export const originNames: Record<string, string> = {
  interactive: "对话", job: "定时任务", webhook: "外部触发", heartbeat: "定期检查",
  subagent: "子代理", openai_api: "接口调用",
};
export const statusNames: Record<string, string> = {
  queued: "排队中", running: "进行中", waiting_approval: "待我处理", completed: "已完成",
  cancelled: "已停止", failed: "失败", interrupted: "已中断", paused: "已暂停",
};
export const resultNames: Record<string, string> = {
  ok: "成功", error: "出错", blocked: "已拦截", denied: "已拒绝",
  pending: "待处理", allowed: "已允许", skipped: "已跳过", cancelled: "已取消", expired: "已过期",
};
export const eventNames: Record<string, string> = {
  "turn.started": "开始执行", "turn.resumed": "恢复执行", "turn.waiting_approval": "等待确认",
  "turn.pause_requested": "请求暂停", "turn.paused": "进度已保存",
  "turn.completed": "执行完成", "turn.failed": "执行失败", "turn.cancelled": "停止执行",
  "turn.interrupted": "执行中断", "tool.started": "调用工具", "tool.finished": "工具返回",
  "message.draft": "开始生成回复", "approval.requested": "请求确认", "approval.decided": "已处理确认",
};
const toolNames: Record<string, string> = {
  read_file: "读取文件", write_file: "写入文件", patch: "修改文件", shell: "运行命令",
  ask_user: "向你提问", subagent: "分配子任务", web_search: "搜索网页", other: "其他工具",
  delete_file: "删除文件", move_file: "移动文件", make_dir: "创建目录", send_file: "发送文件",
  process: "管理进程", execute_code: "执行代码", browser: "操作浏览器", web_extract: "读取网页",
  view_image: "查看图片", vision_analyze: "分析图片", image_generate: "生成图片",
  video_analyze: "分析视频", video_generate: "生成视频", list_dir: "查看目录",
  session_search: "搜索会话", grep: "搜索内容", glob: "查找文件",
  skills_list: "查看技能列表", skill_view: "查看技能", skill_manage: "管理技能",
  manage_connections: "管理连接", manage_catalog: "管理目录", cronjob: "管理定时任务",
  subagent_status: "查询子任务", memory: "管理记忆", todo: "管理任务清单", goal: "更新目标",
  tool_search: "搜索工具", tool_describe: "查看工具信息", tool_call: "调用工具",
};

export function toolName(tool: string | null) {
  return tool ? (Object.hasOwn(toolNames, tool) ? toolNames[tool] : tool) : "工具";
}

export function nextAction(item: ExecutionSummary) {
  switch (item.action) {
    case "queued": return "已排队，等待开始";
    case "pausing": return "等待当前操作结束";
    case "paused": return "回到对话查看已保存的进度";
    case "approval": return `等待你确认 ${item.pending_approvals} 项操作`;
    case "question": return "等待你回答提问";
    case "approval_settled": return "确认已处理，等待继续";
    case "tool_started": return `已开始${toolName(item.tool)}`;
    case "tool_finished": return `${toolName(item.tool)}已返回结果`;
    case "model": return "正在生成回复";
    case "sending": return "等待模型确认收到补充";
    case "completed": return item.incomplete ? "查看已保留的对话和步骤" : "结果已生成，可查看原对话";
    case "failed": return "在原对话查看失败原因";
    case "cancelled": return "可查看停止前的步骤";
    case "interrupted": return "回到对话查看中断位置";
    default: return "任务已开始";
  }
}
export function linkText(item: ExecutionSummary) {
  switch (item.action) {
    case "question": return "去回答";
    case "paused": return "返回任务";
    case "approval": return "去确认";
    case "completed": return "查看结果";
    case "interrupted": return "查看进度";
    default: return "回到对话";
  }
}
export function live(item: ExecutionSummary) {
  return ["queued", "running", "waiting_approval", "paused"].includes(item.status);
}
export function elapsed(item: ExecutionSummary, now: number) {
  if (!item.started_at) return item.status === "queued" ? "待开始" : "耗时待补充";
  const end = item.finished_at ? Date.parse(item.finished_at) : live(item) ? now : NaN;
  const seconds = Math.floor((end - Date.parse(item.started_at)) / 1000);
  if (!Number.isFinite(seconds) || seconds < 0) return "耗时待补充";
  if (seconds < 60) return seconds + " 秒";
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? minutes + " 分 " + seconds % 60 + " 秒" : Math.floor(minutes / 60) + " 小时 " + minutes % 60 + " 分";
}
export function stamp(value: string | null, withDate = true) {
  if (!value || !Number.isFinite(Date.parse(value))) return "无记录";
  return new Date(value).toLocaleString("zh-CN", {
    ...(withDate && { year: "numeric", month: "2-digit", day: "2-digit" }),
    hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false,
  });
}
export function price(usd: number | null) {
  if (usd === null) return "待结算";
  if (usd > 0 && usd < 0.000001) return "< $0.000001";
  return "$" + usd.toFixed(6).replace(/0{1,4}$/, "");
}
