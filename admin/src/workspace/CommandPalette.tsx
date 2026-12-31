import { useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useNavigate } from "react-router-dom";
import {
  Bell,
  Bot,
  Cable,
  Clock3,
  FileText,
  History,
  MessageCircle,
  Moon,
  Plus,
  Search,
  Settings2,
  ShieldCheck,
  Sun,
  X,
} from "lucide-react";
import { api } from "@/api";
import { useAuth } from "@/auth";
import { useAsync, useDebounced } from "@/hooks";
import { useDialog } from "@/components/useDialog";
import { Kbd, StatusDot } from "@/components/primitives";
import { useDevMode } from "@/devMode";
import { useTheme } from "@/theme";
import type { LookupPage } from "@/api-types/LookupPage";
import { botName } from "./BotAvatar";
import { useWorkspace } from "./WorkspaceContext";

interface CommandItem {
  id: string;
  group: string;
  label: string;
  meta?: string;
  status?: "running" | "waiting";
  icon: typeof Search;
  run: () => void;
}

export function CommandPalette({ open, onClose }: { open: boolean; onClose: () => void }) {
  if (!open) return null;
  return <CommandPaletteDialog onClose={onClose} />;
}

function CommandPaletteDialog({ onClose }: { onClose: () => void }) {
  const { token, me } = useAuth();
  const { devMode } = useDevMode();
  const { bots, botNames, botPresence, recentChats, activeBot, selectBot, decisions } = useWorkspace();
  const { preference, cycle } = useTheme();
  const navigate = useNavigate();
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const dialogRef = useRef<HTMLDivElement>(null);
  const debounced = useDebounced(query.trim(), 180);
  useDialog(true, dialogRef, onClose);

  const remote = useAsync(
    async (signal) => {
      if (!debounced || !token) return null;
      try {
        return await api.get<LookupPage>("/v1/lookup", token, { q: debounced, limit: 8 }, signal);
      } catch {
        return null;
      }
    },
    [debounced, token],
  );

  const items = useMemo<CommandItem[]>(() => {
    const term = query.trim().toLowerCase();
    const match = (text: string) => !term || text.toLowerCase().includes(term);
    const go = (to: string) => {
      onClose();
      navigate(to);
    };

    const actions: CommandItem[] = [
      {
        id: "act:new",
        group: "快速操作",
        label: "新建对话",
        meta: "⇧⌘O",
        icon: Plus,
        run: () => go(activeBot ? `/?bot=${activeBot.id}` : "/"),
      },
      {
        id: "act:theme",
        group: "快速操作",
        label: `切换主题（当前：${preference === "dark" ? "深色" : preference === "light" ? "浅色" : "跟随系统"}）`,
        icon: preference === "dark" ? Sun : Moon,
        run: () => {
          cycle();
          onClose();
        },
      },
      {
        id: "act:inbox",
        group: "快速操作",
        label: "待我处理",
        meta: decisions > 0 ? `${decisions} 项` : undefined,
        icon: ShieldCheck,
        run: () => go(me?.execution_records_enabled ? "/executions?filter=attention" : "/approvals"),
      },
      {
        id: "act:jobs",
        group: "快速操作",
        label: "定时任务与自动化",
        icon: Clock3,
        run: () => go("/jobs"),
      },
      {
        id: "act:files",
        group: "快速操作",
        label: "文件与资产库",
        icon: FileText,
        run: () => go("/files"),
      },
      ...(devMode
        ? [
            {
              id: "act:connections",
              group: "快速操作",
              label: "服务与凭证",
              icon: Cable,
              run: () => go("/connections"),
            },
          ]
        : []),
      {
        id: "act:notifications",
        group: "快速操作",
        label: "通知",
        icon: Bell,
        run: () => go("/notifications"),
      },
      {
        id: "act:settings",
        group: "快速操作",
        label: "偏好设置",
        icon: Settings2,
        run: () => go("/settings"),
      },
    ].filter((item) => match(item.label));

    const botItems: CommandItem[] = bots
      .filter((bot) => match(botName(bot, botNames) + " " + bot.description))
      .slice(0, 6)
      .map((bot) => {
        const live = botPresence.get(bot.id);
        return {
          id: "bot:" + bot.id,
          group: "切换助手",
          label: botName(bot, botNames),
          meta: live?.label || bot.model || "跟随账号偏好",
          status: live?.state,
          icon: Bot,
          run: () => {
            onClose();
            selectBot(bot);
          },
        };
      });

    const chatItems: CommandItem[] = recentChats.items
      .filter((chat) => match(chat.title || "新对话"))
      .slice(0, 6)
      .map((chat) => ({
        id: "chat:" + chat.id,
        group: "最近对话",
        label: chat.title || "新对话",
        icon: MessageCircle,
        run: () => go(`/conversations/${chat.id}`),
      }));

    const hitItems: CommandItem[] = (remote.data?.items ?? []).slice(0, 6).map((hit) => {
      const to = hit.project
        ? `/projects/${hit.project}`
        : hit.bot
          ? `/?bot=${encodeURIComponent(hit.bot)}`
          : hit.conversation && hit.kind !== "file"
            ? `/conversations/${hit.conversation}`
            : `/files?select=${encodeURIComponent(hit.file ?? "")}`;
      return {
        id: "hit:" + hit.key,
        group: "检索结果",
        label: hit.title || hit.snippet || hit.source,
        meta: hit.source,
        icon: hit.kind === "file" ? FileText : History,
        run: () => go(to),
      };
    });

    return [...actions, ...botItems, ...chatItems, ...hitItems];
  }, [
    query,
    activeBot,
    preference,
    cycle,
    decisions,
    devMode,
    me?.execution_records_enabled,
    bots,
    botNames,
    botPresence,
    selectBot,
    recentChats.items,
    remote.data,
    navigate,
    onClose,
  ]);

  const safeIndex = items.length ? Math.min(activeIndex, items.length - 1) : 0;

  let lastGroup = "";

  return createPortal(
    <div className="ui-cmd-overlay">
      <div className="animate-fade-in absolute inset-0 bg-scrim backdrop-blur-[2px]" onClick={onClose} aria-hidden="true" />
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label="命令面板"
        className="ui-cmd-panel animate-fade-up"
      >
        <div className="ui-cmd-input-row">
          <Search size={16} strokeWidth={1.5} aria-hidden="true" />
          <input
            autoFocus
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setActiveIndex(0);
            }}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return;
              if (event.key === "ArrowDown" && items.length) {
                event.preventDefault();
                setActiveIndex((safeIndex + 1) % items.length);
              } else if (event.key === "ArrowUp" && items.length) {
                event.preventDefault();
                setActiveIndex((safeIndex - 1 + items.length) % items.length);
              } else if (event.key === "Enter" && items[safeIndex]) {
                event.preventDefault();
                items[safeIndex].run();
              }
            }}
            placeholder="输入命令、切换助手或检索内容"
            aria-label="命令面板搜索"
          />
          <button type="button" className="ws-icon" aria-label="关闭命令面板" onClick={onClose}>
            <X size={16} strokeWidth={1.5} />
          </button>
        </div>
        <div className="ui-cmd-list">
          {items.length === 0 ? (
            <div className="px-4 py-8 text-center text-[13px] text-ink-muted">暂无匹配项</div>
          ) : (
            items.map((item, index) => {
              const showGroup = item.group !== lastGroup;
              lastGroup = item.group;
              const Icon = item.icon;
              return (
                <div key={item.id}>
                  {showGroup && <div className="ui-cmd-group">{item.group}</div>}
                  <button
                    type="button"
                    className="ui-cmd-item"
                    data-active={index === safeIndex}
                    onMouseEnter={() => setActiveIndex(index)}
                    onClick={item.run}
                  >
                    {item.status ? (
                      <StatusDot state={item.status} />
                    ) : (
                      <Icon size={16} strokeWidth={1.5} className="shrink-0 text-ink-muted" />
                    )}
                    <span className="min-w-0 truncate">{item.label}</span>
                    {item.meta ? <small>{item.meta}</small> : null}
                  </button>
                </div>
              );
            })
          )}
        </div>
        <div className="ui-cmd-foot">
          <span>↑↓ 选择 · Enter 执行</span>
          <span>
            <Kbd>Esc</Kbd> 关闭
          </span>
        </div>
      </div>
    </div>,
    document.body,
  );
}
