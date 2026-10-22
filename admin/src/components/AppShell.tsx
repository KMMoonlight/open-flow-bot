import { useEffect, useState } from "react";
import { NavLink, Outlet, useLocation } from "react-router-dom";
import {
  Bell,
  Bot,
  Brain,
  ChevronRight,
  Clock3,
  Cpu,
  LayoutDashboard,
  LogOut,
  Menu,
  MessagesSquare,
  Puzzle,
  ScrollText,
  Server,
  Settings,
  Settings2,
  ShieldCheck,
  Smartphone,
  X,
  type LucideIcon,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import { cn } from "@/components/ui";
import type { Health } from "@/types";

interface NavItem {
  to: string;
  label: string;
  icon: LucideIcon;
  end?: boolean;
}

interface NavGroup {
  label: string;
  items: NavItem[];
}

const groups: NavGroup[] = [
  {
    label: "工作台",
    items: [
      { to: "/", label: "总览", icon: LayoutDashboard, end: true },
      { to: "/conversations", label: "会话", icon: MessagesSquare },
      { to: "/bots", label: "Bot", icon: Bot },
    ],
  },
  {
    label: "自动化",
    items: [
      { to: "/jobs", label: "定时任务", icon: Clock3 },
      { to: "/approvals", label: "审批", icon: ShieldCheck },
      { to: "/notifications", label: "通知", icon: Bell },
    ],
  },
  {
    label: "知识与工具",
    items: [
      { to: "/memories", label: "记忆", icon: Brain },
      { to: "/skills", label: "技能", icon: Puzzle },
      { to: "/mcp", label: "MCP 服务", icon: Server },
    ],
  },
  {
    label: "系统",
    items: [
      { to: "/audit", label: "审计日志", icon: ScrollText },
      { to: "/devices", label: "设备", icon: Smartphone },
      { to: "/config", label: "配置", icon: Settings2 },
      { to: "/models", label: "模型", icon: Cpu },
      { to: "/settings", label: "设置", icon: Settings },
    ],
  },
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
        Wency
      </span>
    </div>
  );
}

function SidebarContent({ onNavigate }: { onNavigate?: () => void }) {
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

      <nav className="min-h-0 flex-1 overflow-y-auto px-2 py-3">
        {groups.map((group) => (
          <div key={group.label} className="mb-3 last:mb-0">
            <div className="mb-1 px-2 text-[10px] font-medium text-ink-faint">
              {group.label}
            </div>
            <div className="space-y-px">
              {group.items.map((item) => (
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
              {me?.name ?? me?.platform ?? "device"}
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

function usePageLabel(): string {
  const location = useLocation();
  const all = groups.flatMap((group) => group.items);
  const match = [...all]
    .sort((a, b) => b.to.length - a.to.length)
    .find((item) =>
      item.end ? location.pathname === item.to : location.pathname.startsWith(item.to),
    );
  return match?.label ?? "控制台";
}

export function AppShell() {
  const [drawer, setDrawer] = useState(false);
  const location = useLocation();
  const label = usePageLabel();
  const token = useAuth().token!;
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

  useEffect(() => {
    setDrawer(false);
  }, [location.pathname]);

  useEffect(() => {
    const timer = window.setInterval(() => health.reload(), 30000);
    return () => window.clearInterval(timer);
  }, [health.reload]);

  return (
    <div className="flex min-h-screen bg-canvas">
      <aside className="fixed inset-y-0 left-0 z-30 hidden w-[208px] border-r border-hairline bg-surface lg:block">
        <SidebarContent />
      </aside>

      {drawer ? (
        <div className="fixed inset-0 z-40 lg:hidden">
          <div
            className="animate-fade-in absolute inset-0 bg-[#1f1e1c]/30"
            onClick={() => setDrawer(false)}
            aria-hidden="true"
          />
          <aside className="animate-fade-up absolute inset-y-0 left-0 w-[248px] border-r border-hairline bg-surface shadow-elevated">
            <button
              type="button"
              onClick={() => setDrawer(false)}
              className="btn btn-ghost absolute right-2 top-2.5 z-10 h-7 w-7 rounded p-0"
              aria-label="关闭菜单"
            >
              <X size={15} />
            </button>
            <SidebarContent onNavigate={() => setDrawer(false)} />
          </aside>
        </div>
      ) : null}

      <div className="flex min-w-0 flex-1 flex-col lg:pl-[208px]">
        <header className="sticky top-0 z-20 border-b border-hairline bg-surface/95 backdrop-blur">
          <div className="mx-auto flex h-11 w-full max-w-[1440px] items-center gap-2 px-3 sm:px-5">
            <button
              type="button"
              onClick={() => setDrawer(true)}
              className="btn btn-ghost h-7 w-7 rounded p-0 lg:hidden"
              aria-label="打开菜单"
            >
              <Menu size={17} />
            </button>
            <div className="flex min-w-0 items-center gap-1 text-[12px] text-ink-faint">
              <span className="hidden sm:inline">Wency</span>
              <ChevronRight size={12} className="hidden sm:inline" />
              <span className="truncate font-medium text-ink-secondary">{label}</span>
            </div>
            <div className="ml-auto flex h-full items-center gap-3 border-l border-hairline pl-3">
              <span
                className="flex items-center gap-1.5 text-[11px] text-ink-faint"
                title={health.data ? `v${health.data.version}` : undefined}
              >
                <span
                  className="sticker-dot"
                  style={{ background: statusColor }}
                />
                <span className="hidden sm:inline">{statusLabel}</span>
              </span>
              <a
                href="/v1/openapi.json"
                target="_blank"
                rel="noreferrer"
                className="text-[11px] text-ink-muted hover:text-ink"
              >
                API 文档
              </a>
            </div>
          </div>
        </header>

        <main className="mx-auto w-full max-w-[1440px] flex-1 px-3 py-4 sm:px-5">
          <Outlet />
        </main>
      </div>
    </div>
  );
}
