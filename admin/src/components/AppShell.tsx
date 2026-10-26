import { useEffect, useState } from "react";
import { NavLink, Outlet, useLocation } from "react-router-dom";
import {
  Activity,
  ArchiveRestore,
  Bell,
  Bot,
  Brain,
  Clock3,
  Cpu,
  BookOpen,
  FolderOpen,
  KeyRound,
  LayoutDashboard,
  LogOut,
  Menu,
  MessagesSquare,
  Package,
  Puzzle,
  ScrollText,
  Search,
  Server,
  Settings,
  Settings2,
  ShieldCheck,
  Smartphone,
  Target,
  Users,
  Webhook,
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
      { to: "/goals", label: "目标", icon: Target },
      { to: "/subagents", label: "子代理", icon: Bot },
    ],
  },
  {
    label: "自动化",
    items: [
      { to: "/jobs", label: "定时任务", icon: Clock3 },
      { to: "/approvals", label: "审批", icon: ShieldCheck },
      { to: "/notifications", label: "通知", icon: Bell },
      { to: "/webhooks", label: "Webhook", icon: Webhook },
      { to: "/hooks", label: "生命周期钩子", icon: Activity },
    ],
  },
  {
    label: "知识与工具",
    items: [
      { to: "/memories", label: "记忆", icon: Brain },
      { to: "/skills", label: "技能", icon: Puzzle },
      { to: "/mcp", label: "MCP 服务", icon: Server },
      { to: "/plugins", label: "插件", icon: Package },
      { to: "/search", label: "搜索", icon: Search },
      { to: "/files", label: "文件", icon: FolderOpen },
      { to: "/snapshots", label: "快照", icon: ArchiveRestore },
    ],
  },
  {
    label: "系统",
    items: [
      { to: "/audit", label: "审计日志", icon: ScrollText },
      { to: "/devices", label: "设备", icon: Smartphone },
      { to: "/users", label: "用户", icon: Users },
      { to: "/secrets", label: "密钥与凭据", icon: KeyRound },
      { to: "/backups", label: "备份", icon: ArchiveRestore },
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

export function AppShell() {
  const [drawer, setDrawer] = useState(false);
  const location = useLocation();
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
  const statusTitle = health.data
    ? `v${health.data.version} · 点击刷新`
    : "点击刷新";

  useEffect(() => {
    setDrawer(false);
  }, [location.pathname]);

  useEffect(() => {
    const timer = window.setInterval(() => health.reload(), 30000);
    return () => window.clearInterval(timer);
  }, [health.reload]);

  const sidebarProps = {
    statusLabel,
    statusColor,
    statusTitle,
    onRefreshStatus: () => health.reload(),
  };

  return (
    <div className="flex min-h-screen bg-canvas">
      <aside className="fixed inset-y-0 left-0 z-30 hidden w-[208px] border-r border-hairline bg-surface lg:block">
        <SidebarContent {...sidebarProps} />
      </aside>

      <button
        type="button"
        onClick={() => setDrawer(true)}
        className="fixed left-3 top-3 z-20 flex h-8 w-8 items-center justify-center rounded border border-hairline bg-surface/95 text-ink-muted shadow-sm backdrop-blur hover:text-ink lg:hidden"
        aria-label="打开菜单"
      >
        <Menu size={16} />
      </button>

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
            <SidebarContent
              onNavigate={() => setDrawer(false)}
              {...sidebarProps}
            />
          </aside>
        </div>
      ) : null}

      <div className="flex min-w-0 flex-1 flex-col lg:pl-[208px]">
        <main className="mx-auto w-full max-w-[1440px] flex-1 px-3 pb-4 pt-14 sm:px-5 lg:py-4">
          <Outlet />
        </main>
      </div>
    </div>
  );
}
