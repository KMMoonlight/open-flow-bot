import { tr } from "@/i18n";
import { PRODUCT_NAME } from "@/brand";
import { desktop, notificationKey } from "@/desktop/bridge";
import { useState } from "react";
import { useAuth } from "@/auth";
import { Button, ErrorBanner, Toggle } from "@/components/ui";
import { useTaskPopups } from "./taskNotices";
import { useAction } from "./useAction";
function DesktopAlerts() {
  const { me } = useAuth();
  const key = notificationKey(me!.user.id);
  const [enabled, setEnabled] = useState(() => localStorage.getItem(key) === "on");
  const { busy, run, error } = useAction();
  async function toggle() {
    if (!enabled && !await desktop?.enableNotifications()) {
      throw new Error(tr("可在 macOS 系统设置中允许 {0} 发送通知", PRODUCT_NAME));
    }
    localStorage.setItem(key, enabled ? "off" : "on");
    setEnabled(!enabled);
  }
  return <div className="up-page py-2">
    <div className="up-row up-spread">
      <span>{tr("{0} 在后台运行时提醒我", PRODUCT_NAME)}</span>
      <Button type="button" loading={busy} onClick={() => run(toggle)}>{enabled ? tr("关闭桌面通知") : tr("开启桌面通知")}</Button>
    </div>
    {error && <ErrorBanner message={error} />}
  </div>;
}

export function NotificationSettings() {
  const { me } = useAuth();
  const { enabled, setEnabled } = useTaskPopups(me!.user.id);
  const [error, setError] = useState(false);
  function toggle(next: boolean) {
    try {
      setEnabled(next);
      setError(false);
    } catch {
      setError(true);
    }
  }
  return <section aria-labelledby="popup-title" className="border-b border-hairline px-4 py-3">
    <div className="flex items-center justify-between gap-4">
      <div>
        <h2 id="popup-title" className="text-base font-semibold text-ink">{tr("任务通知")}</h2>
        <p className="mt-1 text-[13px] text-ink-muted">{tr("本机右上角提醒任务结果、审批和追问。")}</p>
      </div>
      <Toggle checked={enabled} onChange={toggle} ariaLabel={tr("任务通知")} />
    </div>
    {error && <ErrorBanner message={tr("本机未能保存通知设置，请重试。")} />}
    {desktop && <DesktopAlerts />}
  </section>;
}
