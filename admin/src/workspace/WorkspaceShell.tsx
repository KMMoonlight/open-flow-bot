import { animateList } from "@/components/listMotion";
import { Suspense, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Link, NavLink, Outlet, useLocation, useNavigate, useNavigationType } from "react-router-dom";
import {
  ArrowUpRight,
  ChevronDown,
  ChevronRight,
  ChevronsUpDown,
  Clock3,
  Moon,
  FolderKanban,
  FolderOpen,
  History,
  Inbox,
  LogOut,
  Menu,
  MessageSquare,
  Plus,
  Search,
  Settings2,
  X,
} from "lucide-react";
import { BrandMark } from "@/components/BrandMark";
import { enterMenu, enterNavigation, useIdentityMotion, usePageMotion, usePanelShift } from "@/components/motion";
import { useDevMode } from "@/devMode";
import { ThemeToggle, useTheme } from "@/theme";
import { useRoutePanel } from "@/hooks";
import { formatRelative } from "@/api";
import { useAuth } from "@/auth";
import { useDialog } from "@/components/useDialog";
import { BotAvatar, GroupAvatar, UserAvatar, botName } from "./BotAvatar";
import { WorkspaceProvider, useWorkspace } from "./WorkspaceContext";
import { UnreadCount } from "./UnreadCount";
import { Results } from "./Discovery";
import { usePresence } from "./usePresence";
import { dismissMenu, useMenu } from "./dismissMenu";

function Brand() {
  return (
    <Link to="/" className="ws-brand">
      <span className="ws-brand-mark">
        <BrandMark size={22} tone="ink" />
      </span>
      <span>Wency</span>
    </Link>
  );
}

function Navigation({ onNavigate }: { onNavigate?: () => void }) {
  const { me, logout } = useAuth();
  const { devMode } = useDevMode();
  const {
    bots,
    teams,
    projects,
    botNames,
    botPresence,
    conversations,
    recentChats,
    notices,
    decisions,
    summaryOnly,
    activeBot,
    selectBot,
    error,
    refresh,
  } = useWorkspace();
  const location = useLocation();
  const unreadChats = recentChats.items.filter(chat => chat.unreadCount);
  const [query, setQuery] = useState("");
  const { cycle } = useTheme();
  const openSearch = useRef<HTMLButtonElement>(null);
  const closeSearch = () => {
    setSearching(false);
    setQuery("");
    openSearch.current?.focus();
  };
  const [searching, setSearching] = useState(false);
  const [moreBots, setMoreBots] = useState(false);
  const history = !!me?.execution_records_enabled;
  const hasAttention = decisions > 0;
  const inboxTarget = history ? "/executions" : "/approvals";
  const inInbox =
    location.pathname === "/executions" ||
    location.pathname.startsWith("/approvals") ||
    location.pathname.startsWith("/notifications");
  const inLibrary =
    location.pathname.startsWith("/files") ||
    location.pathname.startsWith("/memories") ||
    location.pathname.startsWith("/skills") ||
    location.pathname.startsWith("/snapshots");
  const inAutomation =
    location.pathname.startsWith("/jobs") ||
    location.pathname.startsWith("/goals");
  const accountMenu = useMenu();
  function leave() {
    accountMenu.current?.removeAttribute("open");
    if (searching) closeSearch();
    onNavigate?.();
  }
  const inProjects = location.pathname.startsWith("/projects");
  const inTeams = location.pathname.startsWith("/teams");
  const teamsEnabled = !!(me?.bot_teams_enabled || me?.has_bot_teams);
  const projectsEnabled = !!me?.capabilities?.some(
    (c) => c === "project_sharing" || c === "project_history",
  );
  const showConnections =
    devMode ||
    !!me?.capabilities?.some((c) =>
      ["webdav_documents", "document_history", "report_history", "browser_handoff", "browser_history"].includes(c),
    );
  const term = query.trim();
  const shortcuts = [
    { label: "新建对话", to: activeBot ? "/?bot=" + encodeURIComponent(activeBot.id) : "/", icon: Plus },
    { label: "新建助手", to: "/bots?new=1", icon: Plus },
    ...(me?.bot_teams_enabled ? [{ label: "新建群聊", to: "/teams?new=1", icon: Plus }] : []),
    { label: "更换我的头像", to: "/account?avatar=1", icon: Settings2 },
    { label: "待我处理", to: history ? "/executions?filter=attention" : "/approvals", icon: Inbox },
    { label: "资料库与文件", to: "/files", icon: FolderOpen },
    { label: "定时任务与自动化", to: "/jobs", icon: Clock3 },
    { label: "通知", to: "/notifications", icon: Inbox },
    { label: "偏好设置", to: "/settings", icon: Settings2 },
    ...(showConnections ? [{ label: "服务与凭证", to: "/connections", icon: Settings2 }] : []),
  ].filter(item => term ? item.label.includes(term) : item.icon === Plus);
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
  const visibleBots = moreBots ? sortedBots : sortedBots.slice(0, 6);
  const visibleTeams = teams.slice(0, 6);
  const visibleProjects = projects.slice(0, 5);

  return (
    <div ref={onNavigate ? undefined : enterNavigation} className="ws-navigation">
      <div aria-hidden="true" className="nav-selection" />
      <div className="ws-side-top">
        <Brand />
        <div className="ws-side-actions">
          <button
            type="button"
            className="ws-icon"
            ref={openSearch}
            title="搜索  ⌘K / Ctrl K"
            onClick={() => {
              setSearching(!searching);
              setQuery("");
            }}
            aria-label="搜索工作空间"
            aria-expanded={searching}
          >
            {searching ? <X size={16} strokeWidth={1.5} /> : <Search size={16} strokeWidth={1.5} />}
          </button>
        </div>
      </div>
      {searching && (
        <label ref={enterMenu} className="ws-side-search">
          <Search size={16} strokeWidth={1.5} aria-hidden="true" />
          <input
            autoFocus
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            maxLength={240}
            placeholder="搜索对话、文件或助手"
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return;
              if (event.key === "Escape") {
                event.stopPropagation();
                closeSearch();
              }
              if (event.key === "Enter") {
                event.preventDefault();
                event.currentTarget.closest(".ws-navigation")?.querySelector<HTMLAnchorElement>(".ws-lookup-expand")?.click();
              }
            }}
            aria-label="搜索工作空间"
          />
        </label>
      )}
      {!searching && (
        <nav aria-label="常用功能" className="ws-hub-nav">
          <Link
            to={inboxTarget}
            className={`ws-hub-link ${inInbox ? "is-active" : ""}`}
            onClick={leave}
            aria-current={inInbox ? "page" : undefined}
          >
            <Inbox size={16} strokeWidth={1.5} />
            <span>待办与动态</span>
            {hasAttention && (
              <strong className="ws-nav-count" aria-label={`${decisions} 项待处理`}>
                {decisions > 99 ? "99+" : decisions}
              </strong>
            )}
            {notices > 0 && <i className="ws-unread-dot" title={`${notices} 条未读`} />}
          </Link>
          <Link
            to="/files"
            className={`ws-hub-link ${inLibrary ? "is-active" : ""}`}
            onClick={leave}
            aria-current={inLibrary ? "page" : undefined}
          >
            <FolderOpen size={16} strokeWidth={1.5} />
            <span>资料库</span>
          </Link>
          <Link
            to="/jobs"
            className={`ws-hub-link ${inAutomation ? "is-active" : ""}`}
            onClick={leave}
            aria-current={inAutomation ? "page" : undefined}
          >
            <Clock3 size={16} strokeWidth={1.5} />
            <span>定时任务</span>
          </Link>
        </nav>
      )}
      <div className="ws-side-scroll">
        {searching ? (
          <>
            <nav aria-label="快速操作" className="ws-hub-nav">
              {shortcuts.map(({ label, icon: Icon, to }) => (
                <Link key={to} to={to} className="ws-hub-link" onClick={leave}>
                  <Icon size={16} strokeWidth={1.5} /><span>{label}</span>
                </Link>
              ))}
              {"切换主题".includes(term) && (
                <button type="button" className="ws-hub-link" onClick={() => { cycle(); leave(); }}>
                  <Moon size={16} strokeWidth={1.5} /><span>切换主题</span>
                </button>
              )}
            </nav>
            <Results compact fixed={term ? undefined : "saved"} term={query} leave={leave} />
          </>
        ) : (
          <>
            <div className="ws-section-label">
              <Link to="/bots" onClick={leave}>管理助手</Link>
              <Link to="/bots?new=1" onClick={leave}>
                <Plus size={14} strokeWidth={1.5} />新建助手
              </Link>
            </div>
            <nav ref={animateList} aria-label="助手列表" className="ws-bot-list">
              {visibleBots.map((bot) => {
                const live = botPresence.get(bot.id);
                const preview = recentChats.items.find((item) => item.bot_id === bot.id);
                const name = botName(bot, botNames);
                const newChatLabel = `与「${name}」开始新对话`;
                const hint = live
                  ? live.label
                  : preview
                    ? `继续 · ${summaryOnly ? formatRelative(preview.updated_at) : preview.title || "最近对话"}`
                    : bot.description || "开始新对话";
                const isBotActive =
                  !inTeams &&
                  !inProjects &&
                  !inInbox &&
                  !inLibrary &&
                  !inAutomation &&
                  activeBot?.id === bot.id &&
                  (location.pathname === "/" || location.pathname.startsWith("/conversations/"));
                return (
                  <div key={bot.id} className={`ws-bot-row ${isBotActive ? "is-active" : ""}`}>
                    <button
                      type="button"
                      title={`${name} · ${hint}`}
                      onClick={() => {
                        selectBot(bot);
                        leave();
                      }}
                      aria-current={isBotActive ? "true" : undefined}
                    >
                      <BotAvatar bot={bot} size="sm" status={live?.state} />
                      <span className="ws-bot-row-name">{name}</span>
                      {live ? (
                        <span className="ws-bot-live" data-state={live.state}>
                          {live.state === "waiting" ? "待确认" : "运行中"}
                        </span>
                      ) : null}
                    </button>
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
            {bots.length > 6 && (
              <button
                type="button"
                className="ws-side-empty"
                aria-expanded={moreBots}
                onClick={() => setMoreBots(!moreBots)}
              >
                {moreBots ? "收起" : `其他助手 · ${bots.length - 6}`}
              </button>
            )}
            {(teamsEnabled || projectsEnabled) && (
              <>
                <div className="ws-section-label ws-recent-label">
                  <Link to={teamsEnabled ? "/teams" : "/projects"} onClick={leave}>
                    {teamsEnabled ? "全部群聊" : "全部协作项目"}
                  </Link>
                  {me?.bot_teams_enabled && (
                    <Link to="/teams?new=1" onClick={leave}>
                      <Plus size={14} strokeWidth={1.5} />新建群聊
                    </Link>
                  )}
                </div>
                <nav ref={animateList} aria-label="群聊" className="ws-channel-list">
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
                        {team.my_status === "invited" ? (
                          <span className="ws-bot-live" data-state="waiting">邀请</span>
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
                      <span>协作项目</span>
                    </NavLink>
                  )}
                  {projectsEnabled && projects.length > 5 && (
                    <Link to="/projects" onClick={leave} className="ws-side-empty">
                      全部协作项目 · {projects.length}
                    </Link>
                  )}
                </nav>
              </>
            )}
            {error && (
              <button type="button" className="ws-side-empty" onClick={refresh}>
                重新加载
              </button>
            )}
            <div className="ws-history-bar">
              <NavLink
                to="/conversations"
                end
                onClick={leave}
                className={({ isActive }) => `ws-channel-row ws-history-row ${isActive ? "is-active" : ""}`}
              >
                <History size={15} strokeWidth={1.5} />
                <span>历史对话</span>
              </NavLink>
              {location.pathname !== "/conversations" && unreadChats.length > 0 && (
                <nav aria-label="未读对话">
                  {unreadChats.slice(0, 3).map(chat => (
                    <NavLink key={chat.id} to={`/conversations/${chat.id}`} onClick={leave}
                      className={({ isActive }) => `ws-channel-row ${isActive ? "is-active" : ""}`}>
                      <MessageSquare size={15} strokeWidth={1.5} />
                      <span>{chat.title || "新对话"}</span>
                      <UnreadCount count={chat.unreadCount} />
                    </NavLink>
                  ))}
                </nav>
              )}
            </div>
          </>
        )}
      </div>
      <div className="ws-side-footer">
        <div className="ws-account-row">
          <details className="ws-account-menu" ref={accountMenu} onKeyDown={dismissMenu}>
            <summary className="ws-account-trigger" aria-label="账号与设置">
              <UserAvatar user={me?.user} size="sm" />
              <span className="ws-account-name">{me?.user.name}</span>
              <ChevronsUpDown size={14} strokeWidth={1.5} className="ws-account-chevron" />
            </summary>
            <nav aria-label="账号菜单" className="ws-account-popover">
              <Link to="/account?avatar=1" onClick={leave}>
                更换我的头像
              </Link>
              <Link to="/account" onClick={leave}>
                账号与安全
              </Link>
              {showConnections && (
                <Link to="/connections" onClick={leave}>
                  服务与凭证
                </Link>
              )}
              <Link to="/devices" onClick={leave}>
                登录设备
              </Link>
              <Link to="/settings" onClick={leave}>
                偏好设置
              </Link>
            </nav>
          </details>
          <ThemeToggle />
          <button type="button" className="ws-icon" onClick={logout} aria-label="退出" title="退出登录">
            <LogOut size={16} strokeWidth={1.5} />
          </button>
        </div>
      </div>
    </div>
  );
}

function usePageScroll() {
  const main = useRef<HTMLElement>(null);
  const positions = useRef(new Map<string, number>());
  const { key, pathname, state } = useLocation();
  const type = useNavigationType();
  useLayoutEffect(() => {
    const page = main.current;
    if (!page?.classList.contains("ws-main-page")) return;
    const history = positions.current;
    const top = history.get(type === "POP" ? key : state?.restoreKey) ?? 0;
    const list = ["/search", "/files", "/notifications", "/conversations", "/approvals"].includes(
      pathname,
    );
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
  }, [key, pathname, state, type]);
  return main;
}

function PageContent({ titleSlot }: { titleSlot: HTMLDivElement | null }) {
  const page = usePageMotion<HTMLDivElement>();
  return <div ref={page} className="ws-page-content"><Outlet context={{ titleSlot }} /></div>;
}

function Shell() {
  const location = useLocation();
  const navigate = useNavigate();
  const { activeBot, botNames, botPresence } = useWorkspace();
  const assistant = botName(activeBot, botNames);
  const activeStatus = activeBot ? botPresence.get(activeBot.id)?.state : undefined;
  const main = usePageScroll();
  const chat = location.pathname === "/" || /^\/conversations\/[^/]+$/.test(location.pathname);
  const reviewing = new URLSearchParams(location.search).get("review") === "1";
  const showChatBar = chat && !reviewing;
  const [titleSlot, setTitleSlot] = useState<HTMLDivElement | null>(null);
  const room = /^\/teams\/[^/]+\/?$/.test(location.pathname);
  const [drawer, setDrawer] = useRoutePanel(location.pathname);
  const [details, setDetails] = useRoutePanel(chat ? "chat" : "other");
  const pill = useIdentityMotion<HTMLButtonElement>(showChatBar ? activeBot?.id : undefined);
  const identity = useIdentityMotion<HTMLDivElement>(details ? activeBot?.id : undefined);
  const [desktop, setDesktop] = useState(() => window.matchMedia("(min-width: 1024px)").matches);
  useEffect(() => {
    const openSearch = () => {
      if (!desktop) setDrawer(true);
      requestAnimationFrame(() => {
        const side = document.querySelector(desktop ? ".ws-sidebar" : ".ws-drawer");
        const box = side?.querySelector<HTMLInputElement>(".ws-side-search input");
        if (box) {
          box.focus();
          box.select();
        } else side?.querySelector<HTMLButtonElement>(".ws-side-actions button")?.click();
      });
    };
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
          setDetails(!details);
        }
        return;
      }
      if (event.shiftKey ? key !== "p" : key !== "k") return;
      event.preventDefault();
      openSearch();
    };
    window.addEventListener("keydown", quick);
    window.addEventListener("wency:search", openSearch);
    return () => {
      window.removeEventListener("keydown", quick);
      window.removeEventListener("wency:search", openSearch);
    };
  }, [desktop, setDrawer, details, setDetails, chat, navigate, activeBot]);
  const shellRef = useRef<HTMLDivElement>(null);
  const { present: drawerPresent, panel: drawerRef, scrim: drawerScrim } = usePresence(drawer, "left");
  const { present: detailsPresent, panel: detailsRef, scrim: detailsScrim } = usePresence(details, desktop ? "inline" : "right");
  const column = usePanelShift(detailsPresent && desktop);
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
          <Navigation />
        </aside>
      )}
      {drawerPresent && (
        <div className="ws-drawer-layer" data-state={drawer ? "open" : "closing"}>
          <div ref={drawerScrim} className="ws-scrim" onClick={() => setDrawer(false)} aria-hidden="true" />
          <aside
            ref={drawerRef}
            id="workspace-navigation"
            role="dialog"
            aria-modal="true"
            aria-label="导航菜单"
            className="ws-drawer"
          >
            <button
              className="ws-icon ws-drawer-close"
              type="button"
              aria-label="关闭菜单"
              onClick={() => setDrawer(false)}
            >
              <X size={18} strokeWidth={1.5} />
            </button>
            <Navigation onNavigate={() => setDrawer(false)} />
          </aside>
        </div>
      )}
      <section ref={column} className="ws-main-column">
        {(showChatBar || !desktop) && (
          <header className={`ws-topbar${showChatBar && location.pathname !== "/" ? " has-chat" : ""}`}>
            {!desktop && (
              <button
                type="button"
                className="ws-icon ws-menu-toggle"
                aria-label="打开菜单"
                aria-expanded={drawer}
                aria-controls="workspace-navigation"
                onClick={() => setDrawer(true)}
              >
                <Menu size={18} strokeWidth={1.5} />
              </button>
            )}
            {showChatBar ? (
              <>
                <div className="ws-title-slot" ref={setTitleSlot} />
                <button
                  type="button"
                  ref={pill}
                  className={`ws-bot-pill ${details ? "is-open" : ""}`}
                  aria-label="查看助手详情"
                  aria-describedby="active-assistant"
                  aria-expanded={details}
                  title={assistant}
                  onClick={() => setDetails(!details)}
                >
                  <BotAvatar bot={activeBot} size="sm" status={activeStatus} />
                  <span id="active-assistant" className="ws-bot-pill-name">
                    {assistant}
                  </span>
                  <ChevronDown size={16} strokeWidth={1.5} />
                </button>
              </>
            ) : (
              <Brand />
            )}
          </header>
        )}
        <main ref={main} className={`workspace-main ws-main ${chat || room ? "ws-main-chat" : "ws-main-page"}`}>
          <Suspense fallback={<div className="ws-page-content"><p className="up-meta" role="status">正在加载…</p></div>}>
            <PageContent titleSlot={titleSlot} />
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
            aria-label="助手详情"
          >
            <div className="ws-details-top">
              <span>助手详情</span>
              <button
                type="button"
                className="ws-icon"
                aria-label="关闭详情"
                onClick={() => setDetails(false)}
              >
                <X size={16} strokeWidth={1.5} />
              </button>
            </div>
            <div ref={identity} className="ws-details-identity">
              <BotAvatar bot={activeBot} size="xl" status={activeStatus} />
              <h2>{assistant}</h2>
              <Link className="btn btn-ghost mt-2" to={activeBot ? `/bots?edit=${encodeURIComponent(activeBot.id)}` : "/bots"} onClick={() => setDetails(false)}>
                编辑助手与头像
                <ArrowUpRight size={16} strokeWidth={1.5} />
              </Link>
              {activeBot?.description && <p>{activeBot.description}</p>}
            </div>
            <div className="ws-detail-section">
              <span>模型</span>
              <div className="ws-detail-value">{activeBot?.model || "跟随账号偏好"}</div>
            </div>
            <div className="ws-detail-section">
              <span>职责与提示词</span>
              <p>{activeBot?.system_prompt || "未填写职责"}</p>
            </div>
            <nav className="ws-detail-links">
              <Link to="/memories" onClick={() => setDetails(false)}>
                记忆
                <ChevronRight size={16} strokeWidth={1.5} />
              </Link>
            </nav>
          </aside>
        </>
      )}
    </div>
  );
}

export function WorkspaceShell() {
  return (
    <WorkspaceProvider>
      <Shell />
    </WorkspaceProvider>
  );
}
