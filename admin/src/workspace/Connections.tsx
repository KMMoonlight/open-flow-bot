import { NavLink, Outlet } from "react-router-dom";
import { Cable, KeyRound, type LucideIcon } from "lucide-react";
import { cn } from "@/components/ui";
import { useDocumentTitle } from "@/hooks";

export function WorkspaceConnections() {
  useDocumentTitle("服务连接");
  const tabs: Array<[string, string, LucideIcon]> = [["/connections", "已连接服务", Cable], ["/connections/credentials", "我的凭证", KeyRound]];
  return <div>
    <div className="mb-6"><h1 className="text-2xl font-semibold tracking-tight">连接你的服务</h1><p className="mt-2 max-w-xl text-sm leading-6 text-ink-muted">把常用服务接到 Bot，让它能替你查资料、处理文件和完成工作。凭证仅保存在你的账号中。</p></div>
    <nav aria-label="服务连接" className="mb-5 flex gap-2 border-b border-hairline pb-3">
      {tabs.map(([to, label, Icon]) => <NavLink key={to} to={to} end className={({ isActive }) => cn("btn min-h-10 gap-2 rounded-lg px-3 text-xs", isActive ? "bg-primary-wash text-primary" : "text-ink-muted hover:bg-canvas-deep")}>
        <Icon size={14} />{label}
      </NavLink>)}
    </nav>
    <Outlet />
  </div>;
}
