import { tr } from "@/i18n";
import { useSearchParams } from "react-router-dom";
import { PageHeader, Select } from "@/components/ui";
import { useDocumentTitle } from "@/hooks";

import { lazy, type ReactNode } from "react";
const McpPage = lazy(() => import("@/pages/Mcp").then(m => ({ default: m.McpPage })));
const SecretsPage = lazy(() => import("@/pages/Secrets").then(m => ({ default: m.SecretsPage })));

export function WorkspaceConnections() {
  useDocumentTitle(tr("服务与凭证"));
  const [params, setParams] = useSearchParams();
  const panels: Array<[string, string, ReactNode]> = [
    ["services", tr("已连接服务"), <McpPage title={tr("已连接服务")} embedded />],
    ["credentials", tr("我的凭证"), <SecretsPage title={tr("我的凭证")} embedded />],
  ];
  const selected = panels.find(([key]) => key === params.get("type"))?.[0] ?? "";
  return <div className="animate-fade-up">
    <PageHeader title={tr("服务与凭证")} actions={
      <Select aria-label={tr("服务连接")} value={selected} onChange={e => setParams(e.target.value ? { type:e.target.value } : {})}>
        <option value="">{tr("全部连接")}</option>
        {panels.map(([key,label]) => <option value={key} key={key}>{label}</option>)}
      </Select>
    } />
    <div className="up-stack">
      {panels.filter(([key]) => !selected || key === selected).map(([key,label,content]) =>
        <section key={key} aria-label={label}>{content}</section>
      )}
    </div>
  </div>;
}
