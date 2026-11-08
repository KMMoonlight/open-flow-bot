import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { useAuth } from "@/auth";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import type { Bot, ConversationSummary } from "@/types";

type WorkspaceState = {
  bots: Bot[]; conversations: ConversationSummary[]; activeBot?: Bot;
  loading: boolean; error: string | null;
  selectBot: (bot: Bot) => void; setActiveBotId: (id: string) => void;
  refresh: () => void;
};
const Context = createContext<WorkspaceState | null>(null);
export function WorkspaceProvider({ children }: { children: ReactNode }) {
  const { token } = useAuth();
  const location = useLocation();
  const navigate = useNavigate();
  const [activeBotId, setActiveBotId] = useState("");
  const bots = useAsync(() => api.get<Bot[]>("/v1/bots", token!), [token]);
  const conversations = useAsync(() => api.get<ConversationSummary[]>("/v1/conversations", token!, { limit: 100 }), [token]);
  useEffect(() => {
    const query = new URLSearchParams(location.search).get("bot");
    const id = location.pathname.match(/^\/conversations\/([^/]+)$/)?.[1];
    const conversation = conversations.data?.find((item) => item.id === id);
    if (conversation) setActiveBotId(conversation.bot_id);
    else if (query) setActiveBotId(query);
    else if (location.pathname === "/") setActiveBotId("");
  }, [location.pathname, location.search, conversations.data]);
  // `useCallback` 不是为了性能，是为了**正确性**：下面两个 effect/useMemo 的依赖里
  // 要放 `refresh`。不稳定的 `refresh` 会让它们拿住旧闭包，只能靠"恰好只用到稳定的
  // `reload`"来侥幸正确——那种正确一改代码就没了。
  // 先取出 reload 再建回调：`bots` / `conversations` 这两个对象每次渲染都是新的，
  // 把对象放进依赖会让 `refresh` 也不稳定，等于没做。
  const reloadBots = bots.reload;
  const reloadConversations = conversations.reload;
  const refresh = useCallback(() => {
    reloadBots();
    reloadConversations();
  }, [reloadBots, reloadConversations]);
  // Refresh only when the current view changes or a conversation is updated.
  useEffect(() => {
    refresh();
    const update = () => refresh();
    window.addEventListener("wency:workspace-updated", update);
    return () => window.removeEventListener("wency:workspace-updated", update);
  }, [location.pathname, refresh]);
  const value = useMemo<WorkspaceState>(() => ({
    bots: bots.data ?? [], conversations: conversations.data ?? [],
    activeBot: bots.data?.find((bot) => bot.id === activeBotId) ?? bots.data?.[0],
    loading: bots.loading || conversations.loading, error: bots.error ?? conversations.error,
    selectBot: (bot) => {
      setActiveBotId(bot.id);
      const recent = conversations.data?.find((item) => item.bot_id === bot.id);
      navigate(recent ? `/conversations/${recent.id}` : `/?bot=${encodeURIComponent(bot.id)}`);
    },
    setActiveBotId, refresh,
  }), [bots.data, bots.loading, bots.error, conversations.data, conversations.loading, conversations.error, activeBotId, navigate, refresh]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}
export function useWorkspace() {
  const value = useContext(Context);
  if (!value) throw new Error("WorkspaceProvider is required");
  return value;
}
