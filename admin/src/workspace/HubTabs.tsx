import { NavLink, useLocation } from "react-router-dom";
import { useDevMode } from "@/devMode";

const AUTOMATION_TABS = [
  { to: "/jobs", label: "定时任务", dev: false },
  { to: "/goals", label: "目标", dev: false },
  { to: "/webhooks", label: "事件触发", dev: true },
  { to: "/hooks", label: "自动化钩子", dev: true },
];

const LIBRARY_TABS = [
  { to: "/files", label: "文件", dev: false },
  { to: "/memories", label: "记忆", dev: false },
  { to: "/skills", label: "技能", dev: false },
  { to: "/snapshots", label: "工作区快照", dev: true },
];

const INBOX_TABS = [
  { to: "/executions", label: "执行记录", dev: false },
  { to: "/notifications", label: "通知", dev: false },
  { to: "/approvals", label: "提问与审批", dev: false },
];

export function HubTabs({ group }: { group: "automation" | "library" | "inbox" }) {
  const { devMode } = useDevMode();
  const { pathname } = useLocation();
  if (typeof document !== "undefined" && document.documentElement.dataset.app !== "workspace") {
    return null;
  }
  const source = group === "automation" ? AUTOMATION_TABS : group === "library" ? LIBRARY_TABS : INBOX_TABS;
  const items = source.filter((item) => !item.dev || devMode || pathname === item.to);
  const label = group === "automation" ? "自动化分类" : group === "library" ? "资产与能力分类" : "收件箱分类";
  return (
    <nav aria-label={label} className="ui-tabs-underline mb-4">
      {items.map((item) => (
        <NavLink key={item.to} to={item.to} end>
          {item.label}
        </NavLink>
      ))}
    </nav>
  );
}
