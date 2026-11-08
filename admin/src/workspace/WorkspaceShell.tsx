import { useEffect, useRef, useState } from "react";
import { Link, NavLink, Outlet, useLocation } from "react-router-dom";
import { ArrowUpRight, Bell, Cable, ChevronDown, ChevronRight, Clock3, FileText, LogOut, Menu, MessageCircle, MoreHorizontal, PanelRight, Plus, Search, Settings2, ShieldCheck, Sparkles, X } from "lucide-react";
import { useAuth } from "@/auth";
import { useDialog } from "@/components/useDialog";
import { BotAvatar, botName } from "./BotAvatar";
import { WorkspaceProvider, useWorkspace } from "./WorkspaceContext";
import { usePresence } from "./usePresence";

function Brand() {
  return <Link to="/" className="ws-brand"><span className="ws-brand-mark"><Sparkles size={18} strokeWidth={1.8} /></span><span>Wency</span></Link>;
}
function Navigation({ onNavigate }: { onNavigate?: () => void }) {
  const { me, logout } = useAuth();
  const { bots, conversations, activeBot, selectBot, loading, error, refresh } = useWorkspace();
  const location = useLocation();
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const activeConversation = location.pathname.split("/")[2];
  const visibleBots = bots.filter((bot) => `${botName(bot)} ${bot.description}`.toLowerCase().includes(query.toLowerCase()));
  const recent = conversations.filter((item) => item.title.toLowerCase().includes(query.toLowerCase())).slice(0, 12);
  return <div className="ws-navigation">
    <div className="ws-side-top"><Brand /><div className="ws-side-actions"><button type="button" className="ws-icon" onClick={() => { setSearching((value) => !value); setQuery(""); }} aria-label="搜索 Bot 或对话" aria-expanded={searching}><Search size={17} /></button><Link to={activeBot ? `/?bot=${activeBot.id}` : "/"} onClick={onNavigate} className="ws-icon" aria-label="新对话" title="新对话"><Plus size={21} strokeWidth={1.5} /></Link></div></div>
    {searching && <div className="ws-side-search"><Search size={14} /><input autoFocus value={query} onChange={(event) => setQuery(event.target.value)} placeholder="搜索 Bot 或对话" aria-label="搜索 Bot 或对话" /></div>}
    <div className="ws-side-scroll">
      <div className="ws-section-label"><span>我的 Bot</span><Link to="/bots" onClick={onNavigate} aria-label="管理 Bot" title="管理 Bot"><Settings2 size={13} /></Link></div>
      <nav aria-label="Bot 列表" className="ws-bot-list">
        {visibleBots.map((bot) => {
          const preview = conversations.find((item) => item.bot_id === bot.id);
          return <button key={bot.id} type="button" className={`ws-bot-row ${activeBot?.id === bot.id ? "is-active" : ""}`} onClick={() => { selectBot(bot); onNavigate?.(); }} aria-current={activeBot?.id === bot.id ? "true" : undefined}>
            <BotAvatar bot={bot} /><span className="ws-bot-row-copy"><span className="ws-bot-row-name">{botName(bot)}{bot.name === "Default" && <span className="ws-tiny-tag">默认</span>}</span><span className="ws-bot-preview">{preview?.last_message || bot.description || "开始一段对话"}</span></span>
          </button>;
        })}
        {!loading && visibleBots.length === 0 && <Link to="/bots" className="ws-side-empty" onClick={onNavigate}>{query ? "没有匹配的 Bot" : "添加你的第一个 Bot"}</Link>}
      </nav>
      {error && <button type="button" className="ws-side-empty" onClick={refresh}>暂时无法读取，点击重试</button>}
      <div className="ws-section-label ws-recent-label"><span>最近对话</span><Link to="/conversations" onClick={onNavigate} title="全部对话" aria-label="全部对话"><MoreHorizontal size={16} /></Link></div>
      <nav aria-label="最近对话" className="ws-recent-list">{recent.map((item) => <NavLink key={item.id} to={`/conversations/${item.id}`} onClick={onNavigate} className={`ws-recent-row ${activeConversation === item.id ? "is-active" : ""}`}><MessageCircle size={14} /><span>{item.title}</span></NavLink>)}</nav>
      {!loading && recent.length === 0 && <p className="ws-side-empty">{query ? "没有匹配的对话" : "新的对话会出现在这里"}</p>}
    </div>
    <div className="ws-side-footer">
      <nav aria-label="常用功能" className="ws-quick-links">
        {[["/jobs", "任务", Clock3], ["/files", "文件", FileText], ["/approvals", "确认", ShieldCheck], ["/notifications", "通知", Bell]].map(([to, label, Icon]) => <NavLink key={String(to)} to={String(to)} onClick={onNavigate} className={({ isActive }) => `ws-quick-link ${isActive ? "is-active" : ""}`}><Icon size={16} /><span>{String(label)}</span></NavLink>)}
      </nav>
      <details className="ws-more-tools"><summary className="ws-subtle-link">更多工具<ChevronDown size={13} /></summary><nav aria-label="更多工具">{[["/bots", "管理 Bot"], ["/memories", "记忆"], ["/skills", "技能"], ["/goals", "目标"], ["/subagents", "后台协作"], ["/snapshots", "工作区快照"], ["/search", "搜索历史"], ["/webhooks", "事件触发"], ["/hooks", "自动化钩子"], ["/conversations", "全部对话"]].map(([to, label]) => <Link key={to} to={to} onClick={onNavigate}>{label}</Link>)}</nav></details>
      <div className="ws-account-row"><Link to="/account" className="ws-account" onClick={onNavigate} title="账号与设置"><span className="ws-user-avatar">{me?.user.name.slice(0, 1).toUpperCase()}</span><span><strong>{me?.user.name}</strong><small>账号与设置</small></span></Link><button type="button" className="ws-icon" onClick={logout} aria-label="退出" title="退出登录"><LogOut size={15} /></button></div>
      <NavLink to="/connections" onClick={onNavigate} className="ws-connect"><Cable size={17} /><span>服务与凭证</span><ChevronRight size={14} /></NavLink>
    </div>
  </div>;
}

const pageNames: Record<string, string> = { conversations: "全部对话", bots: "我的 Bot", jobs: "定时任务", files: "我的文件", connections: "服务连接", approvals: "待我确认", notifications: "通知", memories: "记忆", skills: "技能", goals: "目标", subagents: "后台协作", snapshots: "工作区快照", search: "搜索历史", webhooks: "事件触发", hooks: "自动化钩子", account: "我的账号", devices: "登录设备", settings: "偏好设置" };
function Shell() {
  const [drawer, setDrawer] = useState(false);
  const [details, setDetails] = useState(false);
  const drawerPresence = usePresence(drawer);
  const detailsPresence = usePresence(details);
  const [desktop, setDesktop] = useState(() => window.matchMedia("(min-width: 1024px)").matches);
  const drawerRef = useRef<HTMLElement>(null);
  const detailsRef = useRef<HTMLElement>(null);
  const location = useLocation();
  const { activeBot } = useWorkspace();
  const chat = location.pathname === "/" || /^\/conversations\/[^/]+$/.test(location.pathname);
  useDialog(drawerPresence.present, drawerRef, () => setDrawer(false));
  useDialog(detailsPresence.present && !desktop, detailsRef, () => setDetails(false));
  useEffect(() => {
    setDrawer(false);
    if (!chat) setDetails(false);
  }, [location.pathname, chat]);
  useEffect(() => {
    const query = window.matchMedia("(min-width: 1024px)");
    const resize = () => { setDesktop(query.matches); if (query.matches) setDrawer(false); };
    const viewport = window.visualViewport;
    const height = () => document.documentElement.style.setProperty("--viewport-height", `${viewport?.height ?? window.innerHeight}px`);
    query.addEventListener("change", resize); viewport?.addEventListener("resize", height); height();
    return () => { query.removeEventListener("change", resize); viewport?.removeEventListener("resize", height); document.documentElement.style.removeProperty("--viewport-height"); };
  }, []);
  return <div className={`workspace-app ws-app ${details && desktop ? "ws-with-details" : ""}`}>
    <aside className="ws-sidebar"><Navigation /></aside>
    {drawerPresence.present && <div className="ws-drawer-layer" data-state={drawerPresence.state}><div className="ws-scrim" onClick={() => setDrawer(false)} aria-hidden="true" /><aside ref={drawerRef} id="workspace-navigation" role="dialog" aria-modal="true" aria-label="导航菜单" className="ws-drawer"><button className="ws-icon ws-drawer-close" type="button" aria-label="关闭菜单" onClick={() => setDrawer(false)}><X size={18} /></button><Navigation onNavigate={() => setDrawer(false)} /></aside></div>}
    <section className="ws-main-column">
      <header className="ws-topbar">
        <div className="ws-topbar-start"><button type="button" className="ws-icon ws-menu-toggle" aria-label="打开菜单" aria-expanded={drawer} aria-controls="workspace-navigation" onClick={() => setDrawer(true)}><Menu size={20} /></button>{!chat && <span className="ws-page-caption">{pageNames[location.pathname.split("/")[1]] ?? "Wency"}</span>}</div>
        {chat && <button type="button" className={`ws-bot-pill ${details ? "is-open" : ""}`} aria-label="查看 Bot 详情" aria-expanded={details} onClick={() => setDetails((value) => !value)}><BotAvatar key={`avatar-${activeBot?.id}`} bot={activeBot} size="sm" /><span key={activeBot?.id} className="ws-bot-pill-name">{botName(activeBot)}</span><ChevronDown size={13} /></button>}
        <div className="ws-topbar-end">{chat && <><Link to={activeBot ? `/?bot=${activeBot.id}` : "/"} className="ws-icon" aria-label="新对话" title="新对话"><Plus size={19} /></Link><button type="button" className="ws-icon" onClick={() => setDetails((value) => !value)} aria-label="Bot 详情" title="Bot 详情" aria-expanded={details}><PanelRight size={17} /></button></>}</div>
      </header>
      <main className={`workspace-main ws-main ${chat ? "ws-main-chat" : "ws-main-page"}`}><div className="ws-page-content"><Outlet /></div></main>
    </section>
    {detailsPresence.present && <>{!desktop && <div className="ws-details-scrim ws-scrim" data-state={detailsPresence.state} aria-hidden="true" onClick={() => setDetails(false)} />}<aside ref={detailsRef} className="ws-details" data-state={detailsPresence.state} role={desktop ? "complementary" : "dialog"} aria-modal={!desktop || undefined} aria-label="Bot 详情">
      <div className="ws-details-top"><span>Bot 详情</span><button type="button" className="ws-icon" aria-label="关闭详情" onClick={() => setDetails(false)}><X size={18} /></button></div>
      <div className="ws-details-identity"><BotAvatar bot={activeBot} size="xl" /><h2>{botName(activeBot)}</h2><p>{activeBot?.description || "你的日常助手"}</p></div>
      <div className="ws-detail-section"><span>模型</span><div className="ws-detail-value">{activeBot?.model || "跟随默认模型"}</div></div>
      <div className="ws-detail-section"><span>关于这个 Bot</span><p>{activeBot?.system_prompt || "你可以在 Bot 设置中添加它的职责、偏好和工作方式。"}</p></div>
      <nav className="ws-detail-links"><Link to="/memories">记忆<ChevronRight size={15} /></Link><Link to="/jobs">定时任务<ChevronRight size={15} /></Link><Link to="/connections">服务连接<ChevronRight size={15} /></Link><Link to="/bots">管理 Bot<ArrowUpRight size={15} /></Link></nav>
      <Link to={activeBot ? `/?bot=${activeBot.id}` : "/"} onClick={() => setDetails(false)} className="ws-detail-new">开始新对话<Plus size={16} /></Link>
    </aside></>}
  </div>;
}
export function WorkspaceShell() {
  return <WorkspaceProvider><Shell /></WorkspaceProvider>;
}
