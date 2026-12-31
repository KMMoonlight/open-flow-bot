import { NavLink, useLocation } from "react-router-dom";
import type { ComponentProps } from "react";
import { PageHeader } from "@/components/ui";
import { usePhoneLayout } from "@/usePhoneLayout";
import { useDevMode } from "@/devMode";

const AUTOMATION_TABS = [
  { to: "/jobs", label: "定时任务", dev: false },
  { to: "/goals", label: "目标", dev: false },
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

type HubGroup = "automation" | "library" | "inbox";

export function useHubHeading() {
  const phone = usePhoneLayout();
  return phone && typeof document !== "undefined" && document.documentElement.dataset.app === "workspace";
}

export function HubHeader({ group, title, ...props }: ComponentProps<typeof PageHeader> & { group: HubGroup }) {
  const compact = useHubHeading();
  return <>
    <HubTabs group={group} currentAsHeading={compact} />
    <PageHeader {...props} title={compact ? null : title} />
  </>;
}

export function HubTabs({ group, currentAsHeading = false }: {
  group: HubGroup;
  currentAsHeading?: boolean;
}) {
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
          {({ isActive }) => currentAsHeading && isActive ? <h1>{item.label}</h1> : item.label}
        </NavLink>
      ))}
    </nav>
  );
}
