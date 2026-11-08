import { useEffect, useRef, useState } from "react";
import { NavLink, Outlet, useLocation } from "react-router-dom";
import {
  Activity, ArchiveRestore, BookOpen, Cpu, LayoutDashboard, LogOut, Menu,
  Package, ScrollText, Settings2, Users, UserRound, X, type LucideIcon,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import { cn } from "@/components/ui";
import { useDialog } from "@/components/useDialog";
import type { Health } from "@/types";

interface NavItem {
  to: string;
  label: string;
  icon: LucideIcon;
  end?: boolean;
  adminOnly?: boolean;
}

interface NavGroup {
  label: string;
  items: NavItem[];
}

const groups: NavGroup[] = [
  { label: "实例管理", items: [
    { to: "/", label: "总览", icon: LayoutDashboard, end: true },
    { to: "/users", label: "用户", icon: Users },
    { to: "/config", label: "配置", icon: Settings2 },
    { to: "/models", label: "模型", icon: Cpu },
  ] },
  { label: "运维", items: [
    { to: "/backups", label: "备份", icon: ArchiveRestore },
    { to: "/plugins", label: "插件", icon: Package },
    { to: "/audit", label: "审计日志", icon: ScrollText },
    { to: "/account", label: "管理员账号", icon: UserRound },
  ] },
];

function Logo() {
  return (
    <div className="flex items-center gap-2">
      <div className="grid h-6 w-6 grid-cols-2 gap-[2px] rounded-[6px] bg-night p-[5px]">
        <span className="rounded-[1px] bg-sticker-sky" />
        <span className="rounded-[1px] bg-sticker-pink" />
        <span className="rounded-[1px] bg-sticker-purple" />
        <span className="rounded-[1px] bg-white" />
      </div>
      <span className="text-[14px] font-semibold tracking-[-0.2px] text-ink">
        Wency 管理后台
      </span>
    </div>
  );
}

function SidebarContent({
  onNavigate,
  statusLabel,
  statusColor,
  statusTitle,
  onRefreshStatus,
}: {
  onNavigate?: () => void;
  statusLabel: string;
  statusColor: string;
  statusTitle: string;
  onRefreshStatus: () => void;
}) {
  const { me, logout } = useAuth();
  const initials = (me?.user.name ?? "W")
    .split(/\s+/)
    .map((part) => part[0])
    .join("")
    .slice(0, 2)
    .toUpperCase();

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-12 shrink-0 items-center justify-between border-b border-hairline px-4">
        <Logo />
      </div>

      <div className="px-3 pt-3"><a href="/" className="btn btn-secondary w-full">打开用户端 ↗</a></div>
      <nav className="min-h-0 flex-1 overflow-y-auto px-2 py-3">
        {groups.map((group) => (
          <div key={group.label} className="mb-3 last:mb-0">
            <div className="mb-1 px-2 text-[10px] font-medium text-ink-faint">
              {group.label}
            </div>
            <div className="space-y-px">
              {group.items.filter((item) => !item.adminOnly || me?.user.role === "admin").map((item) => (
                <NavLink
                  key={item.to}
                  to={item.to}
                  end={item.end}
                  onClick={onNavigate}
                  className={({ isActive }) =>
                    cn(
                      "group flex items-center gap-2 rounded px-2 py-1.5 text-[13px] font-medium transition-colors",
                      isActive
                        ? "bg-primary-wash text-primary-active"
                        : "text-ink-secondary hover:bg-canvas",
                    )
                  }
                >
                  {({ isActive }) => (
                    <>
                      <item.icon
                        size={15}
                        strokeWidth={1.8}
                        className={
                          isActive
                            ? "text-primary"
                            : "text-ink-faint group-hover:text-ink-muted"
                        }
                      />
                      <span className="flex-1">{item.label}</span>
                    </>
                  )}
                </NavLink>
              ))}
            </div>
          </div>
        ))}

        <div className="mb-0">
          <div className="mb-1 px-2 text-[10px] font-medium text-ink-faint">
            服务
          </div>
          <div className="space-y-px">
            <button
              type="button"
              onClick={onRefreshStatus}
              title={statusTitle}
              className="group flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[13px] font-medium text-ink-secondary transition-colors hover:bg-canvas"
            >
              <Activity
                size={15}
                strokeWidth={1.8}
                className="text-ink-faint group-hover:text-ink-muted"
              />
              <span className="flex-1">连接状态</span>
              <span className="flex shrink-0 items-center gap-1 text-[10px] text-ink-faint">
                <span
                  className="sticker-dot"
                  style={{ background: statusColor }}
                />
                {statusLabel}
              </span>
            </button>
            <NavLink
              to="/api-docs"
              onClick={onNavigate}
              className={({ isActive }) =>
                cn(
                  "group flex items-center gap-2 rounded px-2 py-1.5 text-[13px] font-medium transition-colors",
                  isActive
                    ? "bg-primary-wash text-primary-active"
                    : "text-ink-secondary hover:bg-canvas",
                )
              }
            >
              <BookOpen
                size={15}
                strokeWidth={1.8}
                className="text-ink-faint group-hover:text-ink-muted"
              />
              <span className="flex-1">API 文档</span>
            </NavLink>
          </div>
        </div>
      </nav>

      <div className="shrink-0 border-t border-hairline p-2">
        <div className="flex items-center gap-2 px-1.5 py-1">
          <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-night text-[10px] font-semibold text-white">
            {initials}
          </div>
          <div className="min-w-0 flex-1 leading-tight">
            <div className="truncate text-[12px] font-semibold text-ink">
              {me?.user.name ?? "—"}
            </div>
            <div className="truncate text-[10px] text-ink-faint">
              {me?.user.role === "admin" ? "管理员" : "普通用户"}
            </div>
          </div>
          <button
            type="button"
            onClick={logout}
            title="退出登录"
            aria-label="退出登录"
            className="btn btn-ghost h-7 w-7 rounded p-0"
          >
            <LogOut size={14} strokeWidth={1.8} />
          </button>
        </div>
      </div>
    </div>
  );
}

export function AppShell() {
  const [drawer, setDrawer] = useState(false);
  const drawerRef = useRef<HTMLElement>(null);
  useDialog(drawer, drawerRef, () => setDrawer(false));
  const location = useLocation();
  const { token: authToken, me } = useAuth();
  const token = authToken!;
  const health = useAsync(() => api.get<Health>("/v1/health", token), [token]);
  const connected = !health.error && health.data?.status === "ok";
  const degraded = Boolean(health.error) || health.data?.status === "degraded";
  const statusLabel = health.loading && !health.data
    ? "连接中"
    : degraded
      ? "连接异常"
      : "已连接";
  const statusColor = degraded
    ? "var(--color-sticker-orange)"
    : connected
      ? "var(--color-sticker-green)"
      : "var(--color-ink-faint)";
  const statusTitle = health.data
    ? `v${health.data.version} · 点击刷新`
    : "点击刷新";

  useEffect(() => {
    setDrawer(false);
  }, [location.pathname]);

  useEffect(() => {
    const query = window.matchMedia("(min-width: 1024px)");
    const onChange = () => { if (query.matches) setDrawer(false); };
    query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    const viewport = window.visualViewport;
    const resize = () => document.documentElement.style.setProperty("--viewport-height", `${viewport?.height ?? window.innerHeight}px`);
    resize();
    viewport?.addEventListener("resize", resize);
    return () => {
      viewport?.removeEventListener("resize", resize);
      document.documentElement.style.removeProperty("--viewport-height");
    };
  }, []);

  // 取出稳定的 reload 再进依赖数组：`health` 对象每次渲染都是新的，
  // 直接依赖它会让这个 30 秒轮询每隔一次渲染就重建。
  const reloadHealth = health.reload;
  useEffect(() => {
    const timer = window.setInterval(() => reloadHealth(), 30000);
    return () => window.clearInterval(timer);
  }, [reloadHealth]);

  const sidebarProps = {
    statusLabel,
    statusColor,
    statusTitle,
    onRefreshStatus: () => health.reload(),
  };

  return (
    <div className="app-shell flex min-h-dvh bg-canvas">
      <aside className="fixed inset-y-0 left-0 z-30 hidden w-[208px] border-r border-hairline bg-surface lg:block">
        <SidebarContent {...sidebarProps} />
      </aside>

      <header className="mobile-header fixed inset-x-0 top-0 z-20 flex items-center gap-3 border-b border-hairline bg-surface/95 px-3 backdrop-blur lg:hidden">
        <button type="button" onClick={() => setDrawer(true)}
          className="btn btn-ghost h-11 w-11 shrink-0 p-0"
          aria-label="打开菜单" aria-expanded={drawer} aria-controls="mobile-navigation">
          <Menu size={20} />
        </button>
        <Logo />
        <span className="ml-auto max-w-28 truncate text-[12px] text-ink-muted">{me?.user.name}</span>
      </header>

      {drawer ? (
        <div className="fixed inset-0 z-40 lg:hidden">
          <div
            className="animate-fade-in absolute inset-0 bg-[#1f1e1c]/30"
            onClick={() => setDrawer(false)}
            aria-hidden="true"
          />
          <aside ref={drawerRef} id="mobile-navigation" role="dialog" aria-modal="true" aria-label="导航菜单"
            className="mobile-drawer animate-fade-up absolute inset-y-0 left-0 w-[min(288px,calc(100vw-32px))] border-r border-hairline bg-surface shadow-elevated">
            <button
              type="button"
              onClick={() => setDrawer(false)}
              className="btn btn-ghost absolute right-1 top-0.5 z-10 h-11 w-11 rounded p-0"
              aria-label="关闭菜单"
            >
              <X size={15} />
            </button>
            <SidebarContent
              onNavigate={() => setDrawer(false)}
              {...sidebarProps}
            />
          </aside>
        </div>
      ) : null}

      <div className="flex min-w-0 flex-1 flex-col lg:pl-[208px]">
        <main className="app-main mx-auto w-full min-w-0 max-w-[1440px] flex-1 px-3 pb-4 sm:px-5 lg:py-4">
          <Outlet />
        </main>
      </div>
    </div>
  );
}
