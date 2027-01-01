import { tr, useTranslation } from "@/i18n";
import { useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { CornerDownLeft, MessageSquare, Search, X } from "lucide-react";
import { api, formatRelative } from "@/api";
import type { LookupHit } from "@/api-types/LookupHit";
import type { LookupPage } from "@/api-types/LookupPage";
import { useAuth } from "@/auth";
import { animateList } from "@/components/listMotion";
import { DialogFrame, ErrorBanner, IconButton } from "@/components/ui";
import { useAsync, useDebounced } from "@/hooks";
import { BotAvatar, GroupAvatar, botName } from "./BotAvatar";
import { useWorkspace } from "./WorkspaceContext";

export function WorkspaceSearch({ onClose }: { onClose: () => void }) {
  const { token } = useAuth();
  const { bots, botNames, teams, selectBot, directoryLoading, directoryError, refresh } = useWorkspace();
  const navigate = useNavigate();
  const translate = useTranslation();
  const titleId = useId();
  const listId = useId();
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [query, setQuery] = useState("");
  const [composing, setComposing] = useState(false);
  const [selected, setSelected] = useState("");
  const [previous, setPrevious] = useState<LookupHit[]>([]);
  const term = composing ? "" : query.trim();
  const debounced = useDebounced(term, 180);
  const q = debounced === term ? term : "";
  const offset = previous.length;
  const chats = useAsync(
    signal => q ? api.get<LookupPage>("/v1/lookup", token!, { q, kind: "chat", limit: 60, offset }, signal) : Promise.resolve(null),
    [token, q, offset],
    "conversations",
  );
  const groups = useMemo(() => {
    if (!term) return [];
    const needle = term.toLowerCase();
    const matches = (name: string) => name.toLowerCase().includes(needle);
    const conversations = new Map<string, LookupHit>();
    for (const hit of previous.concat(chats.data?.items ?? [])) {
      if (hit.kind === "chat" && hit.conversation) conversations.set(hit.conversation, hit);
    }
    return [
      {
        label: translate("助手"),
        items: bots.filter(bot => !bot.archived_at && matches(botName(bot, botNames))).map(bot => ({
          key: "bot-" + bot.id,
          name: botName(bot, botNames),
          icon: <BotAvatar bot={bot} size="sm" />,
          detail: "",
          open: () => selectBot(bot),
        })),
      },
      {
        label: translate("群聊"),
        items: teams.filter(team => matches(team.name)).map(team => ({
          key: "team-" + team.id,
          name: team.name,
          icon: <GroupAvatar group={team} size="sm" />,
          detail: team.my_status === "invited" ? translate("邀请") : "",
          open: () => navigate(team.my_status === "invited" ? "/teams" : "/teams/" + team.id),
        })),
      },
      {
        label: translate("会话"),
        items: Array.from(conversations.values()).map(hit => ({
          key: hit.key,
          name: hit.title || translate("未命名会话"),
          icon: <MessageSquare size={16} strokeWidth={1.5} aria-hidden="true" className="mx-1 shrink-0 text-ink-muted" />,
          detail: hit.source + " · " + formatRelative(hit.created_at),
          open: () => navigate("/conversations/" + hit.conversation),
        })),
      },
    ].filter(group => group.items.length);
  }, [translate, term, previous, chats.data, bots, botNames, teams, selectBot, navigate]);
  const items = groups.flatMap(group => group.items);
  const current = items.find(item => item.key === selected) ?? items[0];
  const activeId = current && listId + "-" + current.key;
  const waiting = !q || chats.loading || directoryLoading;
  const error = chats.error ?? directoryError;

  useLayoutEffect(() => {
    if (!list.current) return;
    if (!selected) list.current.scrollTop = 0;
    else if (activeId) document.getElementById(activeId)?.scrollIntoView({ block: "nearest" });
  }, [activeId, selected, term]);

  function choose(item: typeof current) {
    onClose();
    item.open();
  }

  return (
    <DialogFrame open titleId={titleId} width="max-w-xl self-start top-1/4" onClose={onClose}>
      <h2 id={titleId} className="sr-only">{tr("搜索工作空间")}</h2>
      <div className="flex shrink-0 items-center gap-3 py-3 pr-3 pl-5 text-ink-muted has-[input:focus]:text-primary-active">
        <Search size={16} strokeWidth={1.5} className="shrink-0" aria-hidden="true" />
        <input
          ref={input}
          data-autofocus
          className="h-9 min-w-0 flex-1 bg-transparent text-[15px] text-ink outline-none placeholder:text-ink-muted"
          placeholder={tr("搜索会话、助手或群聊")}
          aria-label={tr("搜索工作空间")}
          aria-autocomplete="list"
          aria-controls={current ? listId : undefined}
          aria-activedescendant={activeId}
          maxLength={240}
          autoComplete="off"
          value={query}
          onChange={event => {
            setQuery(event.target.value);
            setSelected("");
            setPrevious([]);
          }}
          onCompositionStart={() => setComposing(true)}
          onCompositionEnd={() => setComposing(false)}
          onKeyDown={event => {
            if (event.nativeEvent.isComposing || composing || event.keyCode === 229) {
              event.stopPropagation();
              return;
            }
            if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === (event.shiftKey ? "p" : "k")) {
              event.preventDefault();
              event.currentTarget.select();
            }
            if (!current) return;
            if (event.key === "ArrowDown" || event.key === "ArrowUp") {
              event.preventDefault();
              const step = event.key === "ArrowDown" ? 1 : -1;
              setSelected(items[(items.indexOf(current) + step + items.length) % items.length].key);
            }
            if (event.key === "Enter") {
              event.preventDefault();
              choose(current);
            }
          }}
        />
        <IconButton icon={X} label={tr("关闭搜索")} onClick={onClose} />
      </div>
      {term && (
        <div ref={list} className="max-h-[50vh] overflow-y-auto overscroll-contain border-t border-hairline p-2">
          {!waiting && current && <span role="status" className="sr-only">{tr("{0} 条搜索结果", items.length)}</span>}
          {current && (
            <div id={listId} role="listbox" aria-label={tr("搜索结果")}>
              {groups.map(group => (
                <div key={group.label} role="group" aria-label={group.label}>
                  <div aria-hidden="true" className="px-3 pt-2 pb-1 text-meta font-medium text-ink-muted">{group.label}</div>
                  <div ref={animateList}>
                    {group.items.map(item => (
                      <div
                        key={item.key}
                        id={listId + "-" + item.key}
                        role="option"
                        aria-selected={current === item}
                        title={item.name}
                        className="flex h-11 cursor-pointer items-center gap-3 rounded-lg px-3 text-sm text-ink aria-selected:bg-selected"
                        onMouseDown={event => event.preventDefault()}
                        onMouseMove={() => setSelected(item.key)}
                        onClick={() => choose(item)}
                      >
                        {item.icon}
                        <span className="min-w-0 flex-1 truncate">{item.name}</span>
                        {item.detail && <span className="max-w-2/5 truncate text-meta text-ink-muted">{item.detail}</span>}
                        {current === item && <CornerDownLeft size={16} strokeWidth={1.5} className="shrink-0 text-ink-muted" aria-hidden="true" />}
                      </div>
                    ))}
                  </div>
                </div>
              ))}
            </div>
          )}
          {error && <ErrorBanner message={error} onRetry={() => {
            if (chats.error) chats.reload();
            if (directoryError) refresh();
            input.current?.focus();
          }} />}
          {waiting ? (
            <p role="status" className="px-3 py-2 text-action text-ink-muted">{tr("正在搜索…")}</p>
          ) : !error && !current ? (
            <p role="status" className="px-3 py-2 text-action text-ink-muted">{tr("没有匹配的会话、助手或群聊")}</p>
          ) : chats.data?.more ? (
            <button type="button" className="btn btn-ghost w-full" onClick={() => {
              setPrevious(previous.concat(chats.data?.items ?? []));
              input.current?.focus();
            }}>{tr("加载更多会话")}</button>
          ) : null}
        </div>
      )}
    </DialogFrame>
  );
}
