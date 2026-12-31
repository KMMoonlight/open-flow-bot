import { NavLink, Outlet } from "react-router-dom";
import { Cable, FileText, Globe2, KeyRound, type LucideIcon } from "lucide-react";
import { PageHeader } from "@/components/ui";
import { useAuth } from "@/auth";
import { useDocumentTitle } from "@/hooks";

export function WorkspaceConnections() {
  useDocumentTitle("服务与凭证");
  const tabs: Array<[string, string, LucideIcon]> = [["/connections", "已连接服务", Cable], ["/connections/credentials", "我的凭证", KeyRound]];
  const { me } = useAuth();
  const reports=me?.capabilities?.some(k => ["github_reports","weekly_drafts","report_history"].includes(k));
  const docs=me?.capabilities?.some(k => ["webdav_documents","document_history"].includes(k));
  if (reports||docs) tabs.push(["/connections/reports",docs?(reports?"文档与周报":"文档"):"周报",FileText]);
  if (me?.capabilities?.some(k => ["browser_handoff","browser_history"].includes(k)))
    tabs.push(["/connections/browser","浏览器登录",Globe2]);
  return <div className="animate-fade-up">
    <PageHeader title="服务与凭证" />
    <nav aria-label="服务连接" className="ui-tabs-underline mb-5">
      {tabs.map(([to, label, Icon]) => <NavLink key={to} to={to} end>
        <Icon size={16} strokeWidth={1.5} />{label}
      </NavLink>)}
    </nav>
    <Outlet />
  </div>;
}
