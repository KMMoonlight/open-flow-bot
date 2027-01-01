import { tr } from "@/i18n";
import { PRODUCT_NAME } from "@/brand";
import { animateList } from "@/components/listMotion";
import { Suspense, useEffect, useLayoutEffect, useRef, useState } from "react";
import { DesktopProject } from "./DesktopProject";
import { Link, Navigate, NavLink, Outlet, useLocation, useNavigate, useNavigationType } from "react-router-dom";
import {
  Users,
  ArrowUpRight,
  ChevronRight,
  Clock3,
  FolderKanban,
  Blocks,
  Cable,
  Loader2,
  Menu,
  MessageCircleQuestion,
  Plus,
  Search,
  Settings,
  ShieldCheck,
  X,
} from "lucide-react";
import { OpenFlowLogo } from "@/components/BrandMark";
import { LogoutButton } from "@/components/LogoutButton";
import { enterNavigation, useIdentityMotion, usePageMotion, usePanelShift } from "@/components/motion";
import { useDevMode } from "@/devMode";
import { desktop as desktopClient, windowDragRegion } from "@/desktop/bridge";
import { UpdateNotice } from "@/desktop/UpdateViews";
import { useRoutePanel } from "@/hooks";
import { formatRelative } from "@/api";
import { useAuth } from "@/auth";
import { useDialog } from "@/components/useDialog";
import { BotAvatar, GroupAvatar, UserAvatar, botName } from "./BotAvatar";
import { WorkspaceProvider, useWorkspace } from "./WorkspaceContext";
import { unreadByBot } from "./recentConversations";
import { UnreadCount } from "./UnreadCount";
import { isSharedRoom, onDesktop, type ListedTeam } from "./sharedTeams";
import { WorkspaceSearch } from "./WorkspaceSearch";
import { FilePanel, useFilePanel } from "./FileDrawer";
import { DetailModelContext, type DetailModel } from "./ModelSelection";
import { usePresence } from "./usePresence";
import { settingsGroups } from "./SettingsLayout";

function Brand() {
  return (
    <Link to="/" className="ws-brand">
      <OpenFlowLogo />
    </Link>
  );
}

function Navigation({ onNavigate: leave, onSearch }: { onNavigate?: () => void; onSearch: () => void }) {
  const { me } = useAuth();
  const { devMode } = useDevMode();
  const {
    bots,
    teams,
    projects,
    botNames,
    botPresence,
    conversations,
    recentChats,
    summaryOnly,
    activeBot,
    selectBot,
    error,
    refresh,
  } = useWorkspace();
  const location = useLocation();
  const botUnread = unreadByBot(recentChats.items);
  const [moreBots, setMoreBots] = useState(false);
  const inSkills = location.pathname.startsWith("/skills");
  const inJobs = location.pathname.startsWith("/jobs");
  const inProjects = location.pathname.startsWith("/projects");
  const inTeams = location.pathname.startsWith("/teams");
  const createTeam = me?.bot_teams_enabled && (!me.capabilities?.includes("desktop_gateway") || onDesktop());
  const teamsEnabled = !!(me?.bot_teams_enabled || me?.has_bot_teams);
  const projectsEnabled = !!me?.capabilities?.some(
    (c) => c === "project_sharing" || c === "project_history",
  );
  const settings = settingsGroups(devMode, me?.capabilities).flatMap(group => group.links);
  const inSettings = settings.some(item => item.to === location.pathname) || location.pathname.startsWith("/settings/");
  const sortedBots = bots
    .map((bot) => {
      const liveRank = botPresence.has(bot.id) ? 500 : 0;
      const activeRank = bot.id === activeBot?.id ? 101 : 0;
      return {
        bot,
        rank: conversations.filter((c) => c.bot_id === bot.id).length + activeRank + liveRank,
      };
    })
    .sort((a, b) => b.rank - a.rank)
    .map(({ bot }) => bot);
  const collapsedBots = sortedBots.filter((bot, index) => index < 6 || botUnread.has(bot.id) || botPresence.has(bot.id));
  const visibleBots = moreBots ? sortedBots : collapsedBots;
  const visibleTeams: ListedTeam[] = teams.slice(0, 6);
  const visibleProjects = projects.slice(0, 5);

  return (
    <div ref={leave ? undefined : enterNavigation} className="ws-navigation">
      <div aria-hidden="true" className="nav-selection" />
      <div className="ws-side-top" {...windowDragRegion}>
        <Brand />
        <div className="ws-side-actions">
          <button
            type="button"
            className="ws-icon"
            title={tr("搜索  ⌘K / Ctrl K")}
            onClick={onSearch}
            aria-label={tr("搜索工作空间")}
            aria-haspopup="dialog"
          >
            <Search size={16} strokeWidth={1.5} />
          </button>
        </div>
      </div>
      <nav aria-label={tr("常用功能")} className="ws-hub-nav">
        <Link
          to="/skills"
          className={`ws-hub-link ${inSkills ? "is-active" : ""}`}
          onClick={leave}
          aria-current={inSkills ? "page" : undefined}
        >
          <Blocks size={16} strokeWidth={1.5} />
          <span>{tr("技能")}</span>
        </Link>
        <NavLink to="/mcp" className={({isActive}) => isActive ? "ws-hub-link is-active" : "ws-hub-link"} onClick={leave}>
          <Cable size={16} strokeWidth={1.5} />
          <span>MCP</span>
        </NavLink>
        <Link
          to="/jobs"
          className={`ws-hub-link ${inJobs ? "is-active" : ""}`}
          onClick={leave}
          aria-current={inJobs ? "page" : undefined}
        >
          <Clock3 size={16} strokeWidth={1.5} />
          <span>{tr("定时任务")}</span>
        </Link>
      </nav>
      <div className="ws-side-scroll">
        <div className="ws-section-label">
          <Link to="/bots" onClick={leave}>{tr("管理助手")}</Link>
          <Link to="/bots?new=1" onClick={leave}>
            <Plus size={14} strokeWidth={1.5} />{tr("新建助手")}
          </Link>
        </div>
        <nav ref={animateList} aria-label={tr("助手列表")} className="ws-bot-list">
          {visibleBots.map((bot) => {
            const live = botPresence.get(bot.id);
            const unread = botUnread.get(bot.id);
            const preview = recentChats.items.find((item) => item.bot_id === bot.id);
            const name = botName(bot, botNames);
            const unreadLabel = unread && tr("查看「{0}」的 {1} 条未读", name, unread.count);
            const newChatLabel = tr("与「{0}」开始新对话", name);
            const hint = live
              ? live.label
              : preview
                ? tr("继续 · {0}", summaryOnly ? formatRelative(preview.updated_at) : preview.title || tr("最近对话"))
                : bot.description || tr("开始新对话");
            const isBotActive =
              !inTeams &&
              !inProjects &&
              !inSkills &&
              !inJobs &&
              activeBot?.id === bot.id &&
              (location.pathname === "/" || location.pathname.startsWith("/conversations/"));
            return (
              <div key={bot.id} className={`ws-bot-row ${isBotActive ? "is-active" : ""}`}>
                <button
                  type="button"
                  title={`${name} · ${hint}`}
                  onClick={() => {
                    selectBot(bot);
                    leave?.();
                  }}
                  aria-current={isBotActive ? "true" : undefined}
                >
                  <BotAvatar bot={bot} size="sm" />
                  <span className="ws-bot-row-name">{name}</span>
                  {live?.state === "question" && (
                    <MessageCircleQuestion className="shrink-0 text-primary-active" size={16} strokeWidth={1.5} role="img" aria-label={tr("待回答")} />
                  )}
                  {live?.state === "approval" && (
                    <ShieldCheck className="shrink-0 text-warning" size={16} strokeWidth={1.5} role="img" aria-label={tr("待确认")} />
                  )}
                  {live?.state === "running" && (
                    <Loader2 className="shrink-0 animate-spin text-primary-active" size={16} strokeWidth={1.5} role="img" aria-label={tr("运行中")} />
                  )}
                </button>
                {unread && (
                  <Link to={`/conversations/${unread.conversationId}`} onClick={leave}
                    className="flex min-w-8 shrink-0 items-center justify-center rounded-lg px-1 hover:bg-surface"
                    aria-label={unreadLabel} title={unreadLabel}>
                    <UnreadCount count={unread.count} />
                  </Link>
                )}
                <Link
                  to={`/?bot=${encodeURIComponent(bot.id)}`}
                  className="ws-icon"
                  aria-label={newChatLabel}
                  title={newChatLabel}
                  onClick={leave}
                >
                  <Plus size={16} strokeWidth={1.5} />
                </Link>
              </div>
            );
          })}
        </nav>
        {bots.length > collapsedBots.length && (
          <button
            type="button"
            className="ws-side-empty"
            aria-expanded={moreBots}
            onClick={() => setMoreBots(!moreBots)}
          >
            {moreBots ? tr("收起") : tr("其他助手 · {0}", bots.length - collapsedBots.length)}
          </button>
        )}
        {(teamsEnabled || projectsEnabled) && (
          <>
            <div className="ws-section-label ws-recent-label">
              <Link to={teamsEnabled ? "/teams" : "/projects"} onClick={leave}>
                {teamsEnabled ? tr("全部群聊") : tr("全部协作项目")}
              </Link>
              {createTeam && (
                <Link to="/teams?new=1" onClick={leave}>
                  <Plus size={14} strokeWidth={1.5} />{tr("新建群聊")}
                </Link>
              )}
            </div>
            <nav ref={animateList} aria-label={tr("群聊")} className="ws-channel-list">
              {teamsEnabled &&
                visibleTeams.map((team) => (
                  <NavLink
                    key={team.id}
                    to={team.my_status === "invited" ? "/teams" : `/teams/${team.id}`}
                    onClick={leave}
                    title={team.name}
                    className={({ isActive }) => `ws-channel-row ${isActive ? "is-active" : ""}`}
                  >
                    <GroupAvatar group={team} size="xs" />
                    <span>{team.name}</span>
                    {isSharedRoom(team.id) && <Users className="shrink-0" size={14} aria-label={tr("共享群")} role="img" />}
                    <UnreadCount count={team.unread_count} />
                    {team.my_status === "invited" ? (
                      <span className="ws-bot-live" data-state="waiting">{tr("邀请")}</span>
                    ) : team.pending_approvals > 0 ? (
                      <strong className="ws-nav-count">{team.pending_approvals}</strong>
                    ) : null}
                  </NavLink>
                ))}
              {projectsEnabled &&
                visibleProjects.map((project) => (
                  <NavLink
                    key={project.id}
                    to={`/projects/${project.id}`}
                    onClick={leave}
                    title={project.title}
                    className={({ isActive }) => `ws-channel-row ${isActive ? "is-active" : ""}`}
                  >
                    <FolderKanban size={15} strokeWidth={1.5} />
                    <span>{project.title}</span>
                  </NavLink>
                ))}
              {projectsEnabled && visibleProjects.length === 0 && !teamsEnabled && (
                <NavLink
                  to="/projects"
                  end
                  onClick={leave}
                  className={({ isActive }) => `ws-channel-row ws-channel-muted ${isActive ? "is-active" : ""}`}
                >
                  <FolderKanban size={15} strokeWidth={1.5} />
                  <span>{tr("协作项目")}</span>
                </NavLink>
              )}
              {projectsEnabled && projects.length > 5 && (
                <Link to="/projects" onClick={leave} className="ws-side-empty">
                  {tr("全部协作项目 · {0}", projects.length)}
                </Link>
              )}
            </nav>
          </>
        )}
        {error && (
          <button type="button" className="ws-side-empty" onClick={refresh}>
            {tr("重新加载")}
          </button>
        )}
      </div>
      <div className="ws-side-footer">
        {desktopClient?.updates && <UpdateNotice updates={desktopClient.updates} leave={leave} />}
        <Link to="/settings" onClick={leave} className="ws-account-trigger" aria-label={tr("设置")} aria-current={inSettings ? "location" : undefined}>
          <UserAvatar user={me?.user} size="sm" />
          <span className="ws-account-name">{me?.user.name}</span>
          <span className="ws-account-settings"><Settings size={16} strokeWidth={1.5} aria-hidden="true" />{tr("设置")}</span>
        </Link>
      </div>
    </div>
  );
}

function usePageScroll() {
  const main = useRef<HTMLElement>(null);
  const positions = useRef(new Map<string, number>());
  const { key, pathname } = useLocation();
  const type = useNavigationType();
  useLayoutEffect(() => {
    const page = main.current;
    if (!page?.classList.contains("ws-main-page")) return;
    const history = positions.current;
    const top = type === "POP" ? history.get(key) ?? 0 : 0;
    const list = ["/files", "/conversations", "/jobs/runs"].includes(pathname);
    if (list || type !== "REPLACE") page.scrollTop = top;
    if (!list) return;
    const observer = new ResizeObserver(() => {
      page.scrollTop = top;
      if (page.scrollTop >= top - 1) observer.disconnect();
    });
    const cancel = () => observer.disconnect();
    if (page.firstElementChild && top > page.scrollTop) observer.observe(page.firstElementChild);
    page.addEventListener("wheel", cancel);
    page.addEventListener("pointerdown", cancel);
    page.addEventListener("keydown", cancel);
    return () => {
      cancel();
      page.removeEventListener("wheel", cancel);
      page.removeEventListener("pointerdown", cancel);
      page.removeEventListener("keydown", cancel);
      history.set(key, page.scrollTop);
      if (history.size > 50) history.delete(history.keys().next().value!);
    };
  }, [key, pathname, type]);
  return main;
}

function PageContent() {
  const page = usePageMotion<HTMLDivElement>();
  return <div ref={page} className="ws-page-content" {...windowDragRegion}><Outlet /></div>;
}

function Shell() {
  const location = useLocation();
  const navigate = useNavigate();
  const { activeBot, botNames, botPresence } = useWorkspace();
  const assistant = botName(activeBot, botNames);
  const activeStatus = activeBot ? botPresence.get(activeBot.id)?.state : undefined;
  const main = usePageScroll();
  const conversation = /^\/conversations\/[^/]+$/.test(location.pathname);
  const chat = location.pathname === "/" || conversation;
  const reviewing = new URLSearchParams(location.search).get("review") === "1";
  const showChatBar = chat && !reviewing;
  const AssistantHeading = conversation ? "h1" : "div";
  const room = /^\/teams\/[^/]+\/?$/.test(location.pathname);
  const [drawer, setDrawer] = useRoutePanel(location.pathname);
  const files = useFilePanel();
  const { dismiss } = files;
  const [details, setDetails] = useRoutePanel(chat ? "chat" : "other");
  const [detailModel, setDetailModel] = useState<DetailModel | null>(null);
  if (files.selection && details) setDetails(false);
  const pill = useIdentityMotion<HTMLButtonElement>(showChatBar ? activeBot?.id : undefined);
  const identity = useIdentityMotion<HTMLDivElement>(details ? activeBot?.id : undefined);
  const [desktop, setDesktop] = useState(() => window.matchMedia("(min-width: 1024px)").matches);
  const [searching, setSearching] = useRoutePanel(location.key);
  const openSearch = () => setSearching(true);
  useEffect(() => {
    const quick = (event: KeyboardEvent) => {
      if (event.isComposing || event.altKey) return;
      const mod = event.ctrlKey || event.metaKey;
      if (!mod) return;
      const key = event.key.toLowerCase();
      if (document.querySelector('[aria-modal="true"]:not(.ws-drawer)')) return;
      if (event.shiftKey && key === "o") {
        event.preventDefault();
        navigate(activeBot ? `/?bot=${activeBot.id}` : "/");
        return;
      }
      if (!event.shiftKey && key === ".") {
        if (chat) {
          event.preventDefault();
          dismiss();
          setDetails(!details);
        }
        return;
      }
      if (event.shiftKey ? key !== "p" : key !== "k") return;
      event.preventDefault();
      setSearching(true);
    };
    window.addEventListener("keydown", quick);
    return () => window.removeEventListener("keydown", quick);
  }, [setSearching, details, setDetails, chat, navigate, activeBot, dismiss]);
  const shellRef = useRef<HTMLDivElement>(null);
  const { present: drawerPresent, panel: drawerRef, scrim: drawerScrim } = usePresence(drawer, "left");
  const { present: detailsPresent, panel: detailsRef, scrim: detailsScrim } = usePresence(details, desktop ? "inline" : "right");
  const column = usePanelShift((!!files.selection || detailsPresent) && desktop);
  useDialog(drawerPresent, drawerRef, () => setDrawer(false));
  useDialog(detailsPresent && !desktop, detailsRef, () => setDetails(false));
  useEffect(() => {
    const query = window.matchMedia("(min-width: 1024px)");
    const resize = () => {
      setDesktop(query.matches);
      if (query.matches) setDrawer(false);
    };
    const viewport = window.visualViewport;
    const height = () => {
      const available = viewport?.height ?? window.innerHeight;
      document.documentElement.style.setProperty("--viewport-height", `${available}px`);
      shellRef.current?.toggleAttribute("data-short", available <= 500);
    };
    query.addEventListener("change", resize);
    viewport?.addEventListener("resize", height);
    height();
    return () => {
      query.removeEventListener("change", resize);
      viewport?.removeEventListener("resize", height);
      document.documentElement.style.removeProperty("--viewport-height");
    };
  }, [setDrawer]);

  return (
    <div ref={shellRef} className={`workspace-app ws-app ${detailsPresent && desktop ? "ws-with-details" : ""}`}>
      {desktop && (
        <aside className="ws-sidebar">
          <Navigation onSearch={openSearch} />
        </aside>
      )}
      {searching && <WorkspaceSearch onClose={() => setSearching(false)} />}
      {drawerPresent && (
        <div className="ws-drawer-layer" data-state={drawer ? "open" : "closing"}>
          <div ref={drawerScrim} className="ws-scrim" onClick={() => setDrawer(false)} aria-hidden="true" />
          <aside
            ref={drawerRef}
            id="workspace-navigation"
            role="dialog"
            aria-modal="true"
            aria-label={tr("导航菜单")}
            className="ws-drawer"
          >
            <button
              className="ws-icon ws-drawer-close"
              type="button"
              aria-label={tr("关闭菜单")}
              onClick={() => setDrawer(false)}
            >
              <X size={18} strokeWidth={1.5} />
            </button>
            <Navigation onSearch={openSearch} onNavigate={() => setDrawer(false)} />
          </aside>
        </div>
      )}
      <section ref={column} className="ws-main-column">
        {(showChatBar || !desktop) && (
          <header className={`ws-topbar${showChatBar && conversation ? " has-chat" : ""}`} {...windowDragRegion}>
            {!desktop && (
              <button
                type="button"
                className="ws-icon ws-menu-toggle"
                aria-label={tr("打开菜单")}
                aria-expanded={drawer}
                aria-controls="workspace-navigation"
                onClick={() => setDrawer(true)}
              >
                <Menu size={18} strokeWidth={1.5} />
              </button>
            )}
            {showChatBar ? (
              <AssistantHeading aria-labelledby={conversation ? "active-assistant" : undefined}>
                <button
                  type="button"
                  ref={pill}
                  className="ws-bot-pill"
                  aria-label={tr("查看助手详情")}
                  aria-describedby="active-assistant"
                  aria-expanded={details}
                  title={assistant}
                  onClick={() => { dismiss(); setDetails(!details); }}
                >
                  <BotAvatar bot={activeBot} size="sm" />
                  <span id="active-assistant" className="ws-bot-pill-name">
                    {assistant}
                  </span>
                </button>
              </AssistantHeading>
            ) : (
              <Brand />
            )}
          </header>
        )}
        <main ref={main} className={`workspace-main ws-main ${chat || room ? "ws-main-chat" : "ws-main-page"}`}>
          <Suspense fallback={<div className="ws-page-content"><p className="up-meta" role="status">{tr("正在加载…")}</p></div>}>
            <FilePanel.Provider value={files}>
              <DetailModelContext.Provider value={detailsPresent ? setDetailModel : null}>
                <PageContent />
              </DetailModelContext.Provider>
            </FilePanel.Provider>
          </Suspense>
        </main>
      </section>
      {detailsPresent && (
        <>
          {!desktop && (
            <div
              ref={detailsScrim}
              className="ws-details-scrim ws-scrim"
              data-state={details ? "open" : "closing"}
              aria-hidden="true"
              onClick={() => setDetails(false)}
            />
          )}
          <aside
            ref={detailsRef}
            className="ws-details"
            data-state={details ? "open" : "closing"}
            role={desktop ? "complementary" : "dialog"}
            aria-modal={!desktop || undefined}
            aria-label={tr("助手详情")}
          >
            <div className="ws-details-top" {...windowDragRegion}>
              <span>{tr("助手详情")}</span>
              <button
                type="button"
                className="ws-icon"
                aria-label={tr("关闭详情")}
                onClick={() => {
                  setDetails(false);
                  if (desktop) pill.current?.focus({ preventScroll: true });
                }}
              >
                <X size={16} strokeWidth={1.5} />
              </button>
            </div>
            <div ref={identity} className="ws-details-identity">
              <BotAvatar bot={activeBot} size="xl" status={activeStatus === "question" || activeStatus === "approval" ? "waiting" : activeStatus} />
              <h2>{assistant}</h2>
              <Link className="btn btn-ghost mt-2" to={activeBot ? `/bots?edit=${encodeURIComponent(activeBot.id)}` : "/bots"} onClick={() => setDetails(false)}>
                {tr("编辑助手与头像")}
                <ArrowUpRight size={16} strokeWidth={1.5} />
              </Link>
              {activeBot?.description && <p>{activeBot.description}</p>}
            </div>
            <div className="ws-detail-section">
              <span>{tr("模型")}</span>
              <div className="ws-detail-value" title={detailModel?.title}>{detailModel?.name ?? tr("加载中…")}</div>
            </div>
            {activeBot?.system_prompt?.trim() && <div className="ws-detail-section">
              <span>{tr("职责与提示词")}</span>
              <p>{activeBot.system_prompt}</p>
            </div>}
            {onDesktop() && activeBot && <DesktopProject key={activeBot.id} bot={activeBot.id} />}
            <nav className="ws-detail-links">
              <Link to="/memories" onClick={() => setDetails(false)}>
                {tr("记忆")}
                <ChevronRight size={16} strokeWidth={1.5} />
              </Link>
            </nav>
          </aside>
        </>
      )}
    </div>
  );
}

function SharedShell() {
  const { me } = useAuth();
  const { pathname } = useLocation();
  const room = /^\/teams\/st-[a-zA-Z0-9_-]+\/?$/.test(pathname);
  if (!room && pathname !== "/teams") return <Navigate to="/teams" replace />;
  return <div className="workspace-app ws-app">
    <aside className="ws-sidebar">
      <div className="flex h-full flex-col items-start gap-4 p-4">
        <Brand />
        <Link to="/teams" className="btn btn-ghost">{tr("共享群聊")}</Link>
        <details className="up-meta">
          <summary>{tr("{0} 桌面端", PRODUCT_NAME)}</summary>
          <p>{tr("个人助手和本机项目在桌面端使用。")}</p>
        </details>
        <span className="mt-auto">{me?.user.name}</span>
        <LogoutButton className="btn btn-ghost" />
      </div>
    </aside>
    <section className="ws-main-column">
      <main className={room ? "workspace-main ws-main ws-main-chat" : "workspace-main ws-main ws-main-page"}>
        <Suspense fallback={<p role="status">{tr("正在打开群聊…")}</p>}><PageContent /></Suspense>
      </main>
    </section>
  </div>;
}

export function WorkspaceShell() {
  const { me } = useAuth();
  return (
    <WorkspaceProvider>
      {me?.capabilities?.includes("desktop_gateway") && !onDesktop() ? <SharedShell /> : <Shell />}
    </WorkspaceProvider>
  );
}
