import type { AuditEntry } from "@/types";

export const auditActions = new Map([
  ["auth.login", "登录账号"],
  ["auth.login_failed", "登录失败"],
  ["auth.password_set", "设置密码"],
  ["auth.password_changed", "修改密码"],
  ["device.revoked", "撤销设备授权"],
  ["device.token_rotated", "更新设备令牌"],
  ["user.created", "创建用户"],
  ["user.updated", "更新用户"],
  ["user.deleted", "删除用户"],
  ["settings.updated", "保存偏好"],
  ["config.updated", "更新实例配置"],
  ["backup.created", "创建备份"],
  ["provider.created", "添加模型服务"],
  ["provider.updated", "更新模型服务"],
  ["provider.deleted", "删除模型服务"],
  ["bot.created", "创建助手"],
  ["bot.updated", "编辑助手"],
  ["bot.settings_updated", "更新助手设置"],
  ["bot.archived", "归档助手"],
  ["bot.restored", "恢复助手"],
  ["conversation.created", "新建对话"],
  ["conversation.updated", "更新对话"],
  ["conversation.branched", "创建对话分支"],
  ["conversation.exported", "导出对话"],
  ["conversation.deleted", "删除对话"],
  ["file.uploaded", "上传文件"],
  ["file.downloaded", "下载文件"],
  ["file.deleted", "删除文件"],
  ["job.created", "创建定时任务"],
  ["job.updated", "更新定时任务"],
  ["job.deleted", "删除定时任务"],
  ["job.triggered", "触发定时任务"],
  ["approval.decided", "处理提问或审批"],
  ["turn.created", "发起任务"],
  ["turn.completed", "任务完成"],
  ["turn.failed", "任务失败"],
  ["turn.cancelled", "任务已取消"],
  ["turn.interrupted", "任务已中断"],
  ["turn.pause_requested", "请求暂停任务"],
  ["turn.resumed", "继续任务"],
]);

export function auditSummary({ action, detail }: Pick<AuditEntry, "action" | "detail">) {
  if (action === "user.updated" && detail && typeof detail === "object") {
    const changes: string[] = [];
    if ("role" in detail) {
      if (detail.role === "admin") changes.push("设为管理员");
      if (detail.role === "user") changes.push("改为普通用户");
    }
    if ("disabled" in detail && typeof detail.disabled === "boolean") {
      changes.push(detail.disabled ? "禁用账号" : "启用账号");
    }
    if ("password_reset" in detail && detail.password_reset === true) changes.push("重置密码");
    if (changes.length) return changes.join("、");
  }
  return auditActions.get(action) ?? action;
}
