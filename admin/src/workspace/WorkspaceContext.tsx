import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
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
  const refresh = () => { bots.reload(); conversations.reload(); };
  // Refresh only when the current view changes or a conversation is updated.
  useEffect(() => {
    refresh();
    const update = () => refresh();
    window.addEventListener("wency:workspace-updated", update);
    return () => window.removeEventListener("wency:workspace-updated", update);
  }, [location.pathname]);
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
  }), [bots.data, bots.loading, bots.error, conversations.data, conversations.loading, conversations.error, activeBotId, navigate]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}
export function useWorkspace() {
  const value = useContext(Context);
  if (!value) throw new Error("WorkspaceProvider is required");
  return value;
}
