import { useEffect, useState } from "react";
import { NavLink, Outlet, useLocation } from "react-router-dom";
import {
  Bell,
  Bot,
  Brain,
  ChevronRight,
  Clock3,
  LayoutDashboard,
  LogOut,
  Menu,
  MessagesSquare,
  Puzzle,
  ScrollText,
  Server,
  Settings,
  ShieldCheck,
  Smartphone,
  X,
  type LucideIcon,
} from "lucide-react";
import { useAuth } from "@/auth";
import { cn } from "@/components/ui";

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
      { to: "/settings", label: "设置", icon: Settings },
    ],
  },
];

function Logo() {
  return (
    <div className="flex items-center gap-2.5">
      <div className="relative grid h-8 w-8 grid-cols-2 gap-[3px] rounded-[9px] bg-night p-[7px] shadow-sm">
        <span className="rounded-[2px] bg-sticker-sky" />
        <span className="rounded-[2px] bg-sticker-pink" />
        <span className="rounded-[2px] bg-sticker-purple" />
        <span className="rounded-[2px] bg-white" />
      </div>
      <div className="leading-none">
        <div className="text-[15px] font-bold tracking-[-0.3px] text-ink">
          Wency
        </div>
        <div className="mt-1 text-[10px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
          Console
        </div>
      </div>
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
      <div className="flex h-16 shrink-0 items-center justify-between border-b border-hairline px-5">
        <Logo />
      </div>

      <div className="mx-3 mt-4 rounded-lg border border-hairline bg-canvas/70 px-3 py-2.5">
        <div className="flex items-center gap-2">
          <span className="sticker-dot" style={{ background: "var(--color-sticker-teal)" }} />
          <span className="text-[11px] font-semibold uppercase tracking-[0.08em] text-ink-faint">
            Personal workspace
          </span>
        </div>
        <div className="mt-1 truncate text-[13px] font-semibold text-ink-secondary">
          {me?.user.name ?? "Wency workspace"}
        </div>
      </div>

      <nav className="min-h-0 flex-1 overflow-y-auto px-3 py-4">
        {groups.map((group) => (
          <div key={group.label} className="mb-5 last:mb-0">
            <div className="mb-1.5 px-2 text-[10px] font-semibold uppercase tracking-[0.12em] text-ink-faint">
              {group.label}
            </div>
            <div className="space-y-0.5">
              {group.items.map((item) => (
                <NavLink
                  key={item.to}
                  to={item.to}
                  end={item.end}
                  onClick={onNavigate}
                  className={({ isActive }) =>
                    cn(
                      "group flex items-center gap-2.5 rounded-md px-2.5 py-[7px] text-[13.5px] font-medium transition-colors",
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
                        strokeWidth={1.8}
                        className={cn(
                          isActive ? "text-primary" : "text-ink-faint group-hover:text-ink-muted",
                        )}
                      />
                      <span className="flex-1">{item.label}</span>
                      {isActive ? (
                        <span className="h-1.5 w-1.5 rounded-full bg-primary" />
                      ) : null}
                    </>
                  )}
                </NavLink>
              ))}
            </div>
          </div>
        ))}
      </nav>

      <div className="shrink-0 border-t border-hairline p-3">
        <div className="flex items-center gap-2.5 rounded-lg px-2 py-2">
          <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-night text-[11px] font-bold text-white">
            {initials}
          </div>
          <div className="min-w-0 flex-1">
            <div className="truncate text-[13px] font-semibold text-ink">
              {me?.user.name ?? "—"}
            </div>
            <div className="truncate text-[11px] text-ink-faint">
              {me?.name ?? me?.platform ?? "device"}
            </div>
          </div>
          <button
            type="button"
            onClick={logout}
            title="退出登录"
            aria-label="退出登录"
            className="btn btn-ghost h-8 w-8 rounded-md p-0"
          >
            <LogOut size={15} strokeWidth={1.8} />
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

  useEffect(() => {
    setDrawer(false);
  }, [location.pathname]);

  return (
    <div className="flex min-h-screen bg-canvas">
      <aside className="fixed inset-y-0 left-0 z-30 hidden w-[248px] border-r border-hairline bg-surface lg:block">
        <SidebarContent />
      </aside>

      {drawer ? (
        <div className="fixed inset-0 z-40 lg:hidden">
          <div
            className="animate-fade-in absolute inset-0 bg-[#1f1e1c]/30 backdrop-blur-[2px]"
            onClick={() => setDrawer(false)}
            aria-hidden="true"
          />
          <aside className="animate-fade-up absolute inset-y-0 left-0 w-[280px] border-r border-hairline bg-surface shadow-elevated">
            <button
              type="button"
              onClick={() => setDrawer(false)}
              className="btn btn-ghost absolute right-3 top-4 z-10 h-8 w-8 rounded-md p-0"
              aria-label="关闭菜单"
            >
              <X size={16} />
            </button>
            <SidebarContent onNavigate={() => setDrawer(false)} />
          </aside>
        </div>
      ) : null}

      <div className="flex min-w-0 flex-1 flex-col lg:pl-[248px]">
        <header className="sticky top-0 z-20 flex h-14 items-center gap-3 border-b border-hairline bg-surface/90 px-4 backdrop-blur-md sm:px-6 lg:px-8">
          <button
            type="button"
            onClick={() => setDrawer(true)}
            className="btn btn-ghost h-8 w-8 rounded-md p-0 lg:hidden"
            aria-label="打开菜单"
          >
            <Menu size={18} />
          </button>
          <div className="flex min-w-0 items-center gap-1.5 text-[13px]">
            <span className="text-ink-faint">Wency</span>
            <ChevronRight size={13} className="text-ink-faint" />
            <span className="truncate font-medium text-ink-secondary">{label}</span>
          </div>
          <div className="ml-auto flex items-center gap-3">
            <span className="hidden items-center gap-1.5 text-[12px] text-ink-faint sm:flex">
              <span
                className="sticker-dot"
                style={{ background: "var(--color-sticker-green)" }}
              />
              已连接
            </span>
            <a
              href="/v1/openapi.json"
              target="_blank"
              rel="noreferrer"
              className="hidden text-[12px] text-ink-muted hover:text-ink sm:block"
            >
              API 文档
            </a>
          </div>
        </header>

        <main className="mx-auto w-full max-w-[1280px] flex-1 px-4 py-6 sm:px-6 sm:py-8 lg:px-8">
          <Outlet />
        </main>

        <footer className="mx-auto w-full max-w-[1280px] px-4 pb-6 sm:px-6 lg:px-8">
          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-4 text-[11px] text-ink-faint">
            <span>Wency agent platform · administration console</span>
            <span className="tabular-nums">{new Date().getFullYear()}</span>
          </div>
        </footer>
      </div>
    </div>
  );
}
