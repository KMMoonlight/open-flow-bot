import { tr } from "@/i18n";
import { LanguagePicker } from "@/components/LanguagePicker";
import { useEffect, useRef, useState } from "react";
import { NavLink, Outlet, useMatch } from "react-router-dom";
import {
  Cpu,
  LayoutDashboard,
  Users,
} from "lucide-react";
import { api } from "@/api";
import { useAuth } from "@/auth";
import { useAsync } from "@/hooks";
import type { Health } from "@/types";
import { OpenFlowLogo, OpenFlowMark } from "@/components/BrandMark";
import { LogoutButton } from "@/components/LogoutButton";
import { enterNavigation, usePageMotion } from "@/components/motion";
import { UserAvatar } from "@/workspace/BotAvatar";
import { cn } from "@/components/ui";
import { ThemeToggle } from "@/theme";

const navigation = [
  { to: "/", get label() { return tr("总览"); }, icon: LayoutDashboard },
  { to: "/users", get label() { return tr("用户"); }, icon: Users },
  { to: "/models", get label() { return tr("模型"); }, icon: Cpu },
];

function SidebarContent({ version }: { version?: string }) {
  const { me } = useAuth();

  return (
    <div ref={enterNavigation} className="admin-navigation flex h-full min-h-0 flex-col">
      <div aria-hidden="true" className="nav-selection" />
      <div className="flex h-14 shrink-0 items-center gap-2 border-b border-hairline px-5">
        <OpenFlowLogo />
        {version && (
          <span className="truncate text-meta font-medium tabular-nums text-ink-muted" title={tr("实例版本 v{0}", version)}>
            v{version}
          </span>
        )}
      </div>

      <nav aria-label={tr("管理后台")} className="admin-sidebar-nav min-h-0 flex-1 space-y-1 overflow-y-auto px-3 py-4">
        {navigation.map(({ to, label, icon: Icon }) => (
          <NavLink
            key={to}
            to={to}
            end
            className={({ isActive }) => cn(
              "admin-nav-item group flex min-h-9 items-center gap-2 rounded-lg px-3 py-2 text-[14px] font-medium transition-colors",
              isActive ? "bg-primary-wash text-primary-active" : "text-ink-secondary hover:bg-canvas",
            )}
          >
            <Icon size={16} strokeWidth={1.5} aria-hidden="true" />
            {label}
          </NavLink>
        ))}
      </nav>

      <div className="shrink-0 border-t border-hairline p-3">
        <LanguagePicker />
        <div className="mt-1 flex items-center gap-2 px-1 py-1">
          <UserAvatar user={me?.user} size="md" />
          <div className="min-w-0 flex-1 leading-tight">
            <div className="truncate text-[13px] font-medium text-ink">
              {me?.user.name ?? "—"}
            </div>
            <div className="mt-1 truncate text-[12px] text-ink-faint">
              {me?.user.role === "admin" ? tr("管理员") : tr("普通用户")}
            </div>
          </div>
          <ThemeToggle className="btn btn-ghost h-8 w-8 rounded-lg p-0" />
          <LogoutButton display="icon" className="btn btn-ghost h-8 w-8 rounded-lg p-0" />
        </div>
      </div>
    </div>
  );
}

export function AppShell() {
  const page = usePageMotion<HTMLElement>();
  const { token } = useAuth();
  const health = useAsync(
    signal => api.get<Health>("/v1/health", token!, undefined, signal),
    [token],
  );
  const onOverview = useMatch("/") !== null;
  const wasOnOverview = useRef(onOverview);
  const reloadHealth = health.reload;
  useEffect(() => {
    if (onOverview && !wasOnOverview.current) reloadHealth();
    wasOnOverview.current = onOverview;
  }, [onOverview, reloadHealth]);

  const [desktop, setDesktop] = useState(() => window.matchMedia("(min-width: 1024px)").matches);

  useEffect(() => {
    const query = window.matchMedia("(min-width: 1024px)");
    const onChange = () => setDesktop(query.matches);
    query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    const viewport = window.visualViewport;
    const resize = () =>
      document.documentElement.style.setProperty(
        "--viewport-height",
        `${viewport?.height ?? window.innerHeight}px`,
      );
    resize();
    viewport?.addEventListener("resize", resize);
    return () => {
      viewport?.removeEventListener("resize", resize);
      document.documentElement.style.removeProperty("--viewport-height");
    };
  }, []);

  if (!desktop) {
    return (
      <div className="flex min-h-dvh flex-col items-center justify-center bg-canvas px-5 py-10">
        <main className="w-full max-w-sm rounded-xl border border-hairline bg-surface p-6 text-center shadow-subtle">
          <div className="mx-auto mb-4 flex h-11 w-11 items-center justify-center rounded-xl border border-hairline bg-canvas">
            <OpenFlowMark />
          </div>
          <h1 className="text-[18px] font-semibold text-ink">
            {tr("在桌面端打开管理后台")}
          </h1>
          <LogoutButton className="btn btn-ghost mt-5 w-full justify-center text-ink-muted" />
        </main>
      </div>
    );
  }

  return (
    <div className="app-shell flex min-h-dvh bg-canvas">
      <aside className="fixed inset-y-0 left-0 z-30 w-[240px] border-r border-hairline bg-surface">
        <SidebarContent version={health.data?.version} />
      </aside>

      <div className="flex min-w-0 flex-1 flex-col pl-[240px]">
        <main ref={page} className="app-main mx-auto w-full min-w-0 max-w-[1360px] flex-1 px-8 py-6">
          <Outlet context={health} />
        </main>
      </div>
    </div>
  );
}
