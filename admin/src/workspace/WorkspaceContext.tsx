import { useBotNames } from "./useBotNames";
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
import type { BotTeam } from "@/api-types/BotTeam";
import type { ExecutionPage } from "@/api-types/ExecutionPage";
import type { ExecutionSummary } from "@/api-types/ExecutionSummary";
import type { ProjectSummary } from "@/api-types/ProjectSummary";
import { activityChanged, useActivity } from "./activity";
import { recentConversations } from "./recentConversations";
import { useProgressRefresh } from "./useProgressRefresh";

export type BotPresence = {
  state: "running" | "waiting";
  label: string;
  conversationId: string;
};

type WorkspaceState = {
  botNames: ReadonlyMap<string, string>;
  bots: Bot[];
  teams: BotTeam[];
  projects: ProjectSummary[];
  conversations: ConversationSummary[];
  activeBot?: Bot;
  recentChats: ReturnType<typeof recentConversations>;
  activeExecutions: ExecutionSummary[];
  botPresence: ReadonlyMap<string, BotPresence>;
  summaryOnly: boolean;
  lastChat?: ConversationSummary;
  unread: Set<string>;
  notices: number;
  decisions: number;
  loading: boolean;
  error: string | null;
  selectBot: (bot: Bot) => void;
  setActiveBotId: (id: string) => void;
  refresh: () => void;
};

const Context = createContext<WorkspaceState | null>(null);

export function WorkspaceProvider({ children }: { children: ReactNode }) {
  const { token, me } = useAuth();
  const trackExecutions = !!me?.execution_records_enabled;
  const teamsEnabled = !!(me?.bot_teams_enabled || me?.has_bot_teams);
  const projectsEnabled = !!me?.capabilities?.some(
    (c) => c === "project_sharing" || c === "project_history",
  );
  const activity = useActivity(token!, !!me?.capabilities?.includes("web_push"), trackExecutions);
  const location = useLocation();
  const navigate = useNavigate();
  const lastKey = `wency.recent.${me?.user.id}.${me?.device_id}`;
  const [lastBotId, setActiveBotId] = useState("");
  const [lastId, setLastId] = useState(() => {
    try {
      return localStorage.getItem(lastKey) ?? "";
    } catch {
      return "";
    }
  });
  const bots = useAsync(
    (signal) => api.get<Bot[]>("/v1/bots", token!, undefined, signal),
    [token],
    "bots",
  );
  const teams = useAsync<BotTeam[]>(
    async (signal) => {
      if (!teamsEnabled) return [];
      try {
        return await api.get<BotTeam[]>("/v1/teams", token!, undefined, signal);
      } catch {
        return [];
      }
    },
    [token, teamsEnabled],
  );
  const projects = useAsync<ProjectSummary[]>(
    async (signal) => {
      if (!projectsEnabled) return [];
      try {
        return await api.get<ProjectSummary[]>("/v1/projects", token!, undefined, signal);
      } catch {
        return [];
      }
    },
    [token, projectsEnabled],
  );
  const params = new URLSearchParams(location.search);
  const botNames = useBotNames(bots.data);
  const summaryOnly = location.pathname.split("/")[1] === "executions" || params.has("turn");
  const conversations = useAsync(
    (signal) =>
      api.get<ConversationSummary[]>(
        "/v1/conversations",
        token!,
        { limit: 100, summary_only: summaryOnly || undefined },
        signal,
      ),
    [token, summaryOnly],
    "conversations",
  );
  const activeFeed = useAsync(
    async (signal) => {
      if (!trackExecutions) return null;
      try {
        return await api.get<ExecutionPage>(
          "/v1/executions",
          token!,
          { filter: "active" },
          signal,
        );
      } catch {
        return null;
      }
    },
    [token, trackExecutions],
    "executions",
  );
  const activeExecutions = useMemo(
    () => activeFeed.data?.items ?? [],
    [activeFeed.data],
  );
  useProgressRefresh(
    activeFeed.reload,
    activeFeed.loading,
    trackExecutions ? (activeExecutions.length > 0 ? 4000 : 12000) : 0,
  );
  const query = params.get("bot");
  const id = location.pathname.match(/^\/conversations\/([^/]+)$/)?.[1];
  const conversation = conversations.data?.find((item) => item.id === id);
  const recentChats = useMemo(
    () => recentConversations(conversations.data ?? [], id),
    [conversations.data, id],
  );
  useEffect(() => {
    activityChanged();
  }, [location.pathname, location.search]);
  const unread = useMemo(() => {
    const all = conversations.data ?? [];
    const ids = new Set<string>();
    for (const notice of activity?.items ?? []) {
      let currentId = notice.conversation;
      while (currentId && !ids.has(currentId)) {
        ids.add(currentId);
        currentId = all.find((item) => item.id === currentId)?.revision_of ?? null;
      }
    }
    return ids;
  }, [activity, conversations.data]);

  const botPresence = useMemo(() => {
    const map = new Map<string, BotPresence>();
    const list = bots.data ?? [];
    const convById = new Map((conversations.data ?? []).map((c) => [c.id, c]));
    for (const exec of activeExecutions) {
      const conv = convById.get(exec.conversation_id);
      const matched =
        (conv?.bot_id ? list.find((b) => b.id === conv.bot_id) : undefined) ??
        list.find((b) => b.name === exec.bot || botNames.get(b.id) === exec.bot);
      if (!matched) continue;
      const waiting = exec.status === "waiting_approval" || exec.pending_approvals > 0;
      const prev = map.get(matched.id);
      if (prev && prev.state === "waiting" && !waiting) continue;
      map.set(matched.id, {
        state: waiting ? "waiting" : "running",
        label: waiting ? `等待确认 · ${exec.goal}` : `进行中 · ${exec.goal}`,
        conversationId: exec.conversation_id,
      });
    }
    return map;
  }, [activeExecutions, bots.data, conversations.data, botNames]);

  const lastChat = conversations.data?.find((item) => item.id === lastId);
  const visited = conversation && !params.has("turn") ? conversation.id : undefined;
  useEffect(() => {
    if (!visited) return;
    try {
      localStorage.setItem(lastKey, visited);
    } catch {
      return;
    }
  }, [lastKey, visited]);
  if (visited && lastId !== visited) setLastId(visited);
  const activeBotId = conversation?.bot_id ?? query ?? (lastBotId || lastChat?.bot_id);

  const reloadBots = bots.reload;
  const reloadTeams = teams.reload;
  const reloadProjects = projects.reload;
  const reloadConversations = conversations.reload;
  const reloadActive = activeFeed.reload;
  useEffect(() => {
    if (teamsEnabled && location.pathname.startsWith("/teams")) reloadTeams();
  }, [teamsEnabled, location.pathname, reloadTeams]);
  useEffect(() => {
    if (projectsEnabled && location.pathname.startsWith("/projects")) reloadProjects();
  }, [projectsEnabled, location.pathname, reloadProjects]);
  const refresh = useCallback(() => {
    reloadBots();
    if (teamsEnabled) reloadTeams();
    if (projectsEnabled) reloadProjects();
    reloadConversations();
    if (trackExecutions) reloadActive();
  }, [reloadBots, reloadTeams, reloadProjects, reloadConversations, reloadActive, teamsEnabled, projectsEnabled, trackExecutions]);
  useEffect(() => {
    const visible = () => {
      if (!document.hidden) refresh();
    };
    document.addEventListener("visibilitychange", visible);
    return () => document.removeEventListener("visibilitychange", visible);
  }, [refresh]);

  const value = useMemo<WorkspaceState>(
    () => ({
      unread,
      lastChat,
      notices: activity?.unread ?? 0,
      decisions: activity?.decisions ?? 0,
      botNames,
      bots: bots.data ?? [],
      teams: teams.data ?? [],
      projects: projects.data ?? [],
      conversations: conversations.data ?? [],
      activeExecutions,
      botPresence,
      summaryOnly,
      recentChats,
      activeBot:
        !activeBotId && lastId && !conversations.data && conversations.loading
          ? undefined
          : bots.data?.find((bot) => bot.id === activeBotId) ??
            bots.data?.find((bot) => bot.name === "Default") ??
            bots.data?.[0],
      loading: bots.loading || conversations.loading,
      error: bots.error ?? conversations.error,
      selectBot: (bot) => {
        setActiveBotId(bot.id);
        const live = botPresence.get(bot.id);
        if (live) {
          navigate(`/conversations/${live.conversationId}`);
          return;
        }
        const recent = recentChats.items.find((item) => item.bot_id === bot.id);
        navigate(recent ? `/conversations/${recent.id}` : `/?bot=${encodeURIComponent(bot.id)}`);
      },
      setActiveBotId,
      refresh,
    }),
    [
      botNames,
      bots.data,
      bots.loading,
      bots.error,
      teams.data,
      projects.data,
      conversations.data,
      conversations.loading,
      conversations.error,
      activeExecutions,
      botPresence,
      activeBotId,
      navigate,
      refresh,
      summaryOnly,
      recentChats,
      unread,
      activity,
      lastChat,
      lastId,
    ],
  );
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export function useWorkspace() {
  const value = useContext(Context);
  if (!value) throw new Error("WorkspaceProvider is required");
  return value;
}
