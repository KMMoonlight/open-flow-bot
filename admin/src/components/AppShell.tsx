import { useEffect, useState } from "react";
import { NavLink, Outlet } from "react-router-dom";
import {
  Activity,
  ArchiveRestore,
  ArrowUpRight,
  BookOpen,
  Cpu,
  LayoutDashboard,
  LogOut,
  Package,
  ScrollText,
  Settings2,
  Users,
  UserRound,
  type LucideIcon,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import { BrandMark } from "@/components/BrandMark";
import { enterNavigation, usePageMotion } from "@/components/motion";
import { UserAvatar } from "@/workspace/BotAvatar";
import { cn } from "@/components/ui";
import { DensityToggle } from "@/density";
import { ThemeToggle } from "@/theme";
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
  {
    label: "实例管理",
    items: [
      { to: "/", label: "总览", icon: LayoutDashboard, end: true },
      { to: "/users", label: "用户", icon: Users },
      { to: "/config", label: "配置", icon: Settings2 },
      { to: "/models", label: "模型", icon: Cpu },
    ],
  },
  {
    label: "运维",
    items: [
      { to: "/backups", label: "备份", icon: ArchiveRestore },
      { to: "/plugins", label: "插件", icon: Package },
      { to: "/audit", label: "审计日志", icon: ScrollText },
      { to: "/account", label: "管理员账号", icon: UserRound },
    ],
  },
];

function Logo() {
  return (
    <div className="flex items-center gap-2">
      <BrandMark size={22} tone="ink" />
      <span className="text-[15px] font-semibold text-ink">
        Wency 管理后台
      </span>
    </div>
  );
}

function SidebarContent({
  statusLabel,
  statusColor,
  statusTitle,
  version,
  onRefreshStatus,
}: {
  statusLabel: string;
  statusColor: string;
  statusTitle: string;
  version?: string;
  onRefreshStatus: () => void;
}) {
  const { me, logout } = useAuth();

  return (
    <div ref={enterNavigation} className="admin-navigation flex h-full min-h-0 flex-col">
      <div aria-hidden="true" className="nav-selection" />
      <div className="flex h-14 shrink-0 items-center justify-between border-b border-hairline px-4">
        <Logo />
      </div>

      <div className="px-3 pt-3">
        <a href="/" className="btn btn-secondary w-full justify-between">
          <span>打开用户端</span>
          <ArrowUpRight size={16} strokeWidth={1.5} className="text-ink-muted" />
        </a>
      </div>

      <nav className="admin-sidebar-nav min-h-0 flex-1 overflow-y-auto px-3 py-4">
        {groups.map((group) => (
          <div key={group.label} className="mt-6 first:mt-0">
            <div className="mb-2 px-3 text-[12px] font-medium text-ink-faint">
              {group.label}
            </div>
            <div className="space-y-1">
              {group.items
                .filter(item => !me?.capabilities?.includes("gateway_only") || !["/backups", "/plugins"].includes(item.to))
                .filter((item) => !item.adminOnly || me?.user.role === "admin")
                .map((item) => (
                  <NavLink
                    key={item.to}
                    to={item.to}
                    end={item.end}
                    className={({ isActive }) =>
                      cn(
                        "admin-nav-item group flex min-h-9 items-center gap-2 rounded-lg px-3 py-2 text-[14px] font-medium transition-colors",
                        isActive
                          ? "bg-primary-wash text-primary-active"
                          : "text-ink-secondary hover:bg-canvas",
                      )
                    }
                  >
                    {({ isActive }) => (
                      <>
                        <item.icon
                          size={16}
                          strokeWidth={1.5}
                          className={
                            isActive
                              ? "text-primary"
                              : "text-ink-muted group-hover:text-ink"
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

        <div className="mt-6">
          <div className="mb-2 px-3 text-[12px] font-medium text-ink-faint">
            服务
          </div>
          <div className="space-y-1">
            <button
              type="button"
              onClick={onRefreshStatus}
              title={statusTitle}
              className="admin-nav-item group flex min-h-9 w-full items-center gap-2 rounded-lg px-3 py-2 text-left text-[14px] font-medium text-ink-secondary transition-colors hover:bg-canvas"
            >
              <Activity
                size={16}
                strokeWidth={1.5}
                className="text-ink-muted group-hover:text-ink"
              />
              <span className="flex-1">连接状态</span>
              <span className="flex shrink-0 items-center gap-2 text-[12px] font-normal text-ink-muted">
                <span
                  className="sticker-dot"
                  style={{ background: statusColor }}
                />
                {statusLabel}
              </span>
            </button>
            <NavLink
              to="/api-docs"
              className={({ isActive }) =>
                cn(
                  "admin-nav-item group flex min-h-9 items-center gap-2 rounded-lg px-3 py-2 text-[14px] font-medium transition-colors",
                  isActive
                    ? "bg-primary-wash text-primary-active"
                    : "text-ink-secondary hover:bg-canvas",
                )
              }
            >
              {({ isActive }) => (
                <>
                  <BookOpen
                    size={16}
                    strokeWidth={1.5}
                    className={
                      isActive
                        ? "text-primary"
                        : "text-ink-muted group-hover:text-ink"
                    }
                  />
                  <span className="flex-1">API 文档</span>
                </>
              )}
            </NavLink>
          </div>
        </div>
      </nav>

      <div className="shrink-0 border-t border-hairline p-3">
        {version ? (
          <div className="mb-2 flex items-center justify-between px-1 text-[11px] text-ink-faint tabular-nums">
            <span>实例版本</span>
            <span className="font-mono">v{version}</span>
          </div>
        ) : null}
        <div className="flex items-center gap-2 px-1 py-1">
          <UserAvatar user={me?.user} size="md" />
          <div className="min-w-0 flex-1 leading-tight">
            <div className="truncate text-[13px] font-medium text-ink">
              {me?.user.name ?? "—"}
            </div>
            <div className="mt-1 truncate text-[12px] text-ink-faint">
              {me?.user.role === "admin" ? "管理员" : "普通用户"}
            </div>
          </div>
          <DensityToggle />
          <ThemeToggle className="btn btn-ghost h-8 w-8 rounded-lg p-0" />
          <button
            type="button"
            onClick={logout}
            title="退出登录"
            aria-label="退出登录"
            className="btn btn-ghost h-8 w-8 rounded-lg p-0"
          >
            <LogOut size={16} strokeWidth={1.5} />
          </button>
        </div>
      </div>
    </div>
  );
}

export function AppShell() {
  const page = usePageMotion<HTMLElement>();
  const { token: authToken, logout } = useAuth();
  const token = authToken!;
  const [desktop, setDesktop] = useState(() => window.matchMedia("(min-width: 1024px)").matches);
  const health = useAsync(() => api.get<Health>("/v1/health", token), [token]);
  const connected = !health.error && health.data?.status === "ok";
  const degraded = Boolean(health.error) || health.data?.status === "degraded";
  const statusLabel = health.loading && !health.data
    ? "连接中"
    : degraded
      ? "连接异常"
      : "已连接";
  const statusColor = degraded
    ? "var(--color-warning)"
    : connected
      ? "var(--color-positive)"
      : "var(--color-ink-faint)";
  const statusTitle = health.data
    ? `v${health.data.version} · 点击刷新`
    : "点击刷新";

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

  const reloadHealth = health.reload;
  useEffect(() => {
    const timer = window.setInterval(() => reloadHealth(), 30000);
    return () => window.clearInterval(timer);
  }, [reloadHealth]);

  if (!desktop) {
    return (
      <div className="flex min-h-dvh flex-col items-center justify-center bg-canvas px-5 py-10">
        <main className="w-full max-w-sm rounded-xl border border-hairline bg-surface p-6 text-center shadow-subtle">
          <div className="mx-auto mb-4 flex h-11 w-11 items-center justify-center rounded-xl border border-hairline bg-canvas">
            <BrandMark size={24} tone="ink" />
          </div>
          <h1 className="text-[18px] font-semibold text-ink">
            在桌面端打开管理后台
          </h1>
          <div className="mt-5 flex flex-col gap-2">
            <a href="/" className="btn btn-primary w-full justify-center">
              打开用户端
              <ArrowUpRight size={16} strokeWidth={1.5} />
            </a>
            <button
              type="button"
              onClick={logout}
              className="btn btn-ghost w-full justify-center text-ink-muted"
            >
              退出登录
            </button>
          </div>
        </main>
      </div>
    );
  }

  return (
    <div className="app-shell flex min-h-dvh bg-canvas">
      <aside className="fixed inset-y-0 left-0 z-30 w-[240px] border-r border-hairline bg-surface">
        <SidebarContent
          statusLabel={statusLabel}
          statusColor={statusColor}
          statusTitle={statusTitle}
          version={health.data?.version}
          onRefreshStatus={() => health.reload()}
        />
      </aside>

      <div className="flex min-w-0 flex-1 flex-col pl-[240px]">
        <main ref={page} className="app-main mx-auto w-full min-w-0 max-w-[1360px] flex-1 px-8 py-6">
          <Outlet />
        </main>
      </div>
    </div>
  );
}
