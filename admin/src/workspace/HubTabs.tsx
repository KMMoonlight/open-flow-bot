import { tr } from "@/i18n";
import { Link, matchPath, useLocation } from "react-router-dom";
import type { ReactNode } from "react";
import { PageHeader } from "@/components/ui";

const JOB_TABS = [
  { to: "/jobs", get label() { return tr("任务管理"); } },
  { to: "/jobs/runs", get label() { return tr("执行记录"); } },
];

export function JobsHeader({ title, actions }: {
  title: string;
  actions?: ReactNode;
}) {
  const { pathname } = useLocation();
  const current = JOB_TABS.find(item => matchPath(item.to, pathname));
  if (!current || document.documentElement.dataset.app !== "workspace") {
    return <PageHeader title={title} actions={actions} />;
  }
  return (
    <header className="ws-hub-header mb-4 flex flex-wrap items-center justify-between gap-x-4 border-b border-hairline">
      <nav aria-label={tr("定时任务分类")} className="ui-tabs-underline border-b-0">
        {JOB_TABS.map(item => (
          <Link key={item.to} to={item.to} aria-current={item === current ? "page" : undefined} className="min-h-13">
            {item === current ? <h1>{item.label}</h1> : item.label}
          </Link>
        ))}
      </nav>
      {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
    </header>
  );
}
