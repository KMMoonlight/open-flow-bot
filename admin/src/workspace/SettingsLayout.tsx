import { tr } from "@/i18n";
import { Camera, History, KeyRound, Laptop, SlidersHorizontal, UserRound, Webhook } from "lucide-react";
import { NavLink, Outlet } from "react-router-dom";
import { useAuth } from "@/auth";
import { LogoutButton } from "@/components/LogoutButton";
import { enterNavigation } from "@/components/motion";
import { useDevMode } from "@/devMode";

export function settingsGroups(devMode: boolean, capabilities: string[] = []) {
  const connections = devMode || capabilities.some(key =>
    ["webdav_documents", "document_history", "report_history", "browser_handoff", "browser_history"].includes(key),
  );
  return [
    {
      title: tr("工作空间"),
      links: [
        { label: tr("偏好设置"), to: "/settings", icon: SlidersHorizontal },
        { label: tr("历史对话"), to: "/conversations", icon: History },
        { label: tr("事件触发"), to: "/webhooks", icon: Webhook },
        ...(devMode ? [{ label: tr("工作区快照"), to: "/snapshots", icon: Camera }] : []),
        ...(connections ? [{ label: tr("服务与凭证"), to: "/connections", icon: KeyRound }] : []),
      ],
    },
    {
      title: tr("个人账号"),
      links: [
        { label: tr("账号与安全"), to: "/account", icon: UserRound },
        { label: tr("登录设备"), to: "/devices", icon: Laptop },
      ],
    },
  ];
}

export function SettingsLayout() {
  const { me } = useAuth();
  const { devMode } = useDevMode();
  return (
    <div className="grid gap-8 lg:grid-cols-[160px_minmax(0,1fr)] lg:[&:lang(en)]:grid-cols-[212px_minmax(0,1fr)]">
      <nav ref={enterNavigation} aria-label={tr("设置分类")} className="relative isolate self-start lg:sticky lg:top-6">
        <span aria-hidden="true" className="nav-selection" />
        <div className="flex min-h-10 items-center px-3 text-xl font-semibold">{tr("设置")}</div>
        {settingsGroups(devMode, me?.capabilities).map(({ title, links }) => (
          <div key={links[0].to} role="group" aria-label={title} className="mt-6 space-y-1">
            <div className="px-3 pb-1 text-meta font-medium text-ink-muted">{title}</div>
            {links.map(({ to, label, icon: Icon }) => (
              <NavLink key={to} to={to} className={({ isActive }) => isActive ? "ws-hub-link is-active" : "ws-hub-link"}>
                <Icon size={16} strokeWidth={1.5} aria-hidden="true" />
                {label}
              </NavLink>
            ))}
          </div>
        ))}
        <div className="mt-4 border-t border-hairline pt-4">
          <LogoutButton display="both" className="ws-hub-link w-full" />
        </div>
      </nav>
      <div className="ws-settings-panel min-w-0">
        <Outlet />
      </div>
    </div>
  );
}
