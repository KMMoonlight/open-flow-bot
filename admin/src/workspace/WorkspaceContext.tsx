import { tr, useTranslation } from "@/i18n";
import { PRODUCT_NAME } from "@/brand";
import { desktop } from "@/desktop/bridge";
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
import { useToast } from "@/components/ui";
import { useAuth } from "@/auth";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import type { Bot, ConversationSummary } from "@/types";
import type { BotTeam } from "@/api-types/BotTeam";
import type { ExecutionPage } from "@/api-types/ExecutionPage";
import type { ProjectSummary } from "@/api-types/ProjectSummary";
import { TaskPopups } from "./TaskPopups";
import { activityChanged, useActivity } from "./activity";
import { teamSources } from "./sharedTeams";
import { recentConversations } from "./recentConversations";
import { useProgressRefresh } from "./useProgressRefresh";

export type BotPresence = {
  state: "running" | "question" | "approval";
  label: string;
  conversationId: string;
};

type WorkspaceState = {
  botNames: ReadonlyMap<string, string>;
  bots: Bot[];
  teams: BotTeam[];
  directoryLoading: boolean;
  directoryError: string | null;
  projects: ProjectSummary[];
  conversations: ConversationSummary[];
  activeBot?: Bot;
  recentChats: ReturnType<typeof recentConversations>;
  botPresence: ReadonlyMap<string, BotPresence>;
  summaryOnly: boolean;
  unread: ReadonlyMap<string, number>;
  loading: boolean;
  error: string | null;
  selectBot: (bot: Bot) => void;
  setActiveBotId: (id: string) => void;
  refresh: () => void;
};

const Context = createContext<WorkspaceState | null>(null);

export function WorkspaceProvider({ children }: { children: ReactNode }) {
  const { token, me } = useAuth();
  const groupsOnly = !!me?.capabilities?.includes("desktop_gateway") && !desktop?.local;
  const trackExecutions = !groupsOnly && !!me?.execution_records_enabled;
  const gateway = !!me?.capabilities?.includes("desktop_gateway");
  const teamsEnabled = !!(me?.bot_teams_enabled || me?.has_bot_teams);
  const projectsEnabled = !groupsOnly && !!me?.capabilities?.some(
    (c) => c === "project_sharing" || c === "project_history",
  );
  const { feed: activity, popups, dismiss } = useActivity(groupsOnly ? "" : token!, !!me?.capabilities?.includes("web_push"), trackExecutions, me!.user.id);
  const toast = useToast();
  const location = useLocation();
  const navigate = useNavigate();
  useEffect(() => {
    if (!desktop) return;
    const openError = () => toast.push(tr("打开链接失败，请检查默认浏览器"), "error");
    const memory = () => toast.push(tr("钥匙串保存失败，重新打开 {0} 时请再次登录", PRODUCT_NAME), "error");
    const stop = desktop.listen(navigate);
    window.addEventListener("wency:open-error", openError);
    window.addEventListener("wency:session-memory", memory);
    return () => {
      stop();
      window.removeEventListener("wency:open-error", openError);
      window.removeEventListener("wency:session-memory", memory);
    };
  }, [navigate, toast]);
  const lastKey = `wency.recent.${desktop ? desktop.server + ":" : ""}${me?.user.id}.${me?.device_id}`;
  const [lastBotId, setActiveBotId] = useState("");
  const [lastId, setLastId] = useState(() => {
    try {
      return localStorage.getItem(lastKey) ?? "";
    } catch {
      return "";
    }
  });
  const bots = useAsync(
    (signal) => groupsOnly ? Promise.resolve([] as Bot[]) : api.get<Bot[]>("/v1/bots", token!, undefined, signal),
    [token, groupsOnly],
    "bots",
  );
  const teams = useAsync(
    (signal) => teamsEnabled ? teamSources(token!, signal, gateway) : Promise.resolve({ groups: [], error: null }),
    [token, teamsEnabled, gateway],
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
  const summaryOnly = location.pathname === "/jobs/runs" || params.has("turn");
  const conversations = useAsync(
    (signal) =>
      groupsOnly ? Promise.resolve([] as ConversationSummary[]) : api.get<ConversationSummary[]>(
        "/v1/conversations",
        token!,
        { limit: 200, pinned_first: true, summary_only: summaryOnly || undefined },
        signal,
      ),
    [token, summaryOnly, groupsOnly],
    "conversations",
  );
  const activeFeed = useAsync(
    async (signal) => {
      if (!trackExecutions) return [];
      const load = (filter: "active" | "attention") =>
        api.get<ExecutionPage>("/v1/executions", token!, { filter }, signal)
          .then(page => page.items).catch(() => []);
      const [running, attention] = await Promise.all([load("active"), load("attention")]);
      return [...attention.filter(item => item.pending_approvals > 0), ...running];
    },
    [token, trackExecutions],
    "executions",
  );
  useProgressRefresh(
    activeFeed.reload,
    activeFeed.loading,
    trackExecutions ? (activeFeed.data?.length ? 4000 : 12000) : 0,
  );
  const query = params.get("bot");
  const id = location.pathname.match(/^\/conversations\/([^/]+)$/)?.[1];
  const conversation = conversations.data?.find((item) => item.id === id);
  const unread = useMemo(
    () => new Map(activity?.conversation_unread?.map(item => [item.conversation, item.count])),
    [activity?.conversation_unread],
  );
  const recentChats = useMemo(
    () => recentConversations(conversations.data ?? [], id, unread, "recent"),
    [conversations.data, id, unread],
  );
  useEffect(() => {
    activityChanged();
  }, [location.pathname, location.search]);

  const translate = useTranslation();
  const botPresence = useMemo(() => {
    const map = new Map<string, BotPresence>();
    const list = bots.data ?? [];
    const convById = new Map((conversations.data ?? []).map((c) => [c.id, c]));
    for (const exec of activeFeed.data ?? []) {
      const conv = convById.get(exec.conversation_id);
      const matched =
        (conv?.bot_id ? list.find((b) => b.id === conv.bot_id) : undefined) ??
        list.find((b) => b.name === exec.bot || botNames.get(b.id) === exec.bot);
      if (!matched || map.has(matched.id)) continue;
      const state = exec.pending_approvals > 0 ? (exec.action === "question" ? "question" : "approval") : "running";
      map.set(matched.id, {
        state,
        label: `${state === "question" ? translate("待回答") : state === "approval" ? translate("待确认") : translate("进行中")} · ${exec.goal}`,
        conversationId: exec.conversation_id,
      });
    }
    return map;
  }, [translate, activeFeed.data, bots.data, conversations.data, botNames]);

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
      botNames,
      bots: bots.data ?? [],
      teams: teams.data?.groups ?? [],
      directoryLoading: bots.loading || teams.loading,
      directoryError: bots.error ?? teams.error ?? teams.data?.error ?? null,
      projects: projects.data ?? [],
      conversations: conversations.data ?? [],
      botPresence,
      summaryOnly,
      recentChats,
      activeBot:
        !activeBotId && lastId && !conversations.data && conversations.loading
          ? undefined
          : bots.data?.find((bot) => bot.id === activeBotId) ?? bots.data?.[0],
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
      teams.loading,
      teams.error,
      projects.data,
      conversations.data,
      conversations.loading,
      conversations.error,
      botPresence,
      activeBotId,
      navigate,
      refresh,
      summaryOnly,
      recentChats,
      unread,
      lastId,
    ],
  );
  return <Context.Provider value={value}>
    {children}
    <TaskPopups notices={popups} dismiss={dismiss} conversations={value.conversations} />
  </Context.Provider>;
}

export function useWorkspace() {
  const value = useContext(Context);
  if (!value) throw new Error("WorkspaceProvider is required");
  return value;
}
