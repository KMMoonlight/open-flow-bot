import { PRODUCT_NAME } from "@/brand";
import { useRef, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { Plus, Search } from "lucide-react";
import { desktop } from "@/desktop/bridge";
import { McpDialog } from "./McpDialog";
import { StatusDot } from "@/components/primitives";
import "./skillMarket.css";
import { useAuth } from "@/auth";
import { api, errorMessage } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Button, ConfirmDialog, ErrorBanner, Input, LoadingRows, PageHeader, useToast } from "@/components/ui";
import type { McpServer, McpTool } from "@/types";

type Listing = { name: string; summary: string; service?: string; url?: string; source?: string };
const catalog: Listing[] = [
  { name: "CSV 统计", service: "csv", summary: "按列统计 CSV 数据的行数、总和、平均值和最大最小值。" },
  { name: "世界时间", service: "time", summary: "查询各地当前时间，换算不同时区的日期和时间。" },
  {
    name: "DeepWiki",
    url: "https://mcp.deepwiki.com/mcp",
    summary: "查阅公开 GitHub 仓库的文档，了解代码结构和实现。",
    source: "https://docs.devin.ai/work-with-devin/deepwiki-mcp",
  },
  {
    name: "Microsoft Learn",
    url: "https://learn.microsoft.com/api/mcp",
    summary: "检索微软技术文档、开发指南和代码示例。",
    source: "https://learn.microsoft.com/en-us/training/support/mcp-developer-reference",
  },
];

function matches(server: McpServer, item: Listing) {
  return item.url
    ? server.url?.replace(/\/$/, "") === item.url
    : server.command === "wency-mcp" && server.args.length === 1 && server.args[0] === item.service;
}

export function McpPage({ title = "MCP", embedded = false }: { title?: string; embedded?: boolean }) {
  const auth = useAuth();
  const [params, setParams] = useSearchParams();
  const installed = embedded || params.get("tab") === "installed";
  const [query, setQuery] = useState("");
  const [installing, setInstalling] = useState("");
  const [issue, setIssue] = useState("");
  const lock = useRef(false);
  const allowCommand = !!desktop?.local || auth.me?.user.role === "admin";
  const token = auth.token!;
  const toast = useToast();
  const [editor, setEditor] = useState<McpServer | "new" | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<McpServer | null>(null);
  const [refreshingId, setRefreshingId] = useState<string | null>(null);
  const [togglingId, setTogglingId] = useState<string | null>(null);
  useDocumentTitle(embedded ? "服务与凭证" : title);

  const servers = useAsync(() => api.get<McpServer[]>("/v1/mcp/servers", token), [token]);
  const tools = useAsync(
    () => (installed ? api.get<McpTool[]>("/v1/mcp/tools", token) : Promise.resolve([])),
    [token, installed]
  );

  function saved(server: McpServer) {
    setEditor(null);
    const current = servers.data ?? [];
    servers.setData(
      current.some((item) => item.id === server.id)
        ? current.map((item) => (item.id === server.id ? server : item))
        : [server, ...current]
    );
    tools.reload();
    if (!servers.data) servers.reload();
    setQuery("");
    setIssue("");
    if (!embedded && !installed) setParams({ tab: "installed" });
  }

  async function install(item: Listing) {
    if (lock.current || !servers.data || servers.data.some((s) => matches(s, item))) return;
    lock.current = true;
    setInstalling(item.name);
    setIssue("");
    try {
      const body = item.service ? { command: "wency-mcp", args: [item.service] } : { url: item.url };
      const added = await api.post<McpServer>("/v1/mcp/servers", token, {
        name: item.name,
        enabled: true,
        ...body,
      });
      servers.setData([added, ...servers.data]);
      tools.reload();
      if (added.connected) toast.push("已安装 " + added.name);
      else {
        setParams({ tab: "installed" });
        setQuery("");
      }
    } catch (error) {
      setIssue(errorMessage(error));
      servers.reload();
    } finally {
      lock.current = false;
      setInstalling("");
    }
  }

  async function toggle(server: McpServer) {
    setTogglingId(server.id);
    try {
      await api.patch<McpServer>(`/v1/mcp/servers/${server.id}`, token, {
        enabled: !server.enabled,
      });
      servers.reload();
      tools.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setTogglingId(null);
    }
  }

  async function refreshServer(server: McpServer) {
    setRefreshingId(server.id);
    try {
      const result = await api.post<{ tools: McpTool[] }>(`/v1/mcp/servers/${server.id}/refresh`, token);
      toast.push(`${server.name} 已加载 ${result.tools.length} 个工具`);
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      servers.reload();
      tools.reload();
      setRefreshingId(null);
    }
  }

  async function remove() {
    if (!deleteTarget) return;
    setBusy(true);
    try {
      await api.delete(`/v1/mcp/servers/${deleteTarget.id}`, token);
      toast.push("MCP 服务已卸载");
      setDeleteTarget(null);
      servers.reload();
      tools.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  const filter = (...values: string[]) => values.join(" ").toLowerCase().includes(query.trim().toLowerCase());
  const items = catalog.filter(
    (item) => (!item.service || desktop?.local) && filter(item.name, item.summary, item.url ?? "本机")
  );
  const list = (servers.data ?? []).filter((s) => filter(s.name, s.url ?? s.command ?? ""));
  const locked = !!(installing || togglingId || refreshingId || busy || servers.loading);

  return (
    <div className="animate-fade-up">
      <PageHeader
        title={title}
        level={embedded ? 2 : 1}
        actions={
          <Button icon={Plus} disabled={locked} onClick={() => setEditor("new")}>
            添加服务
          </Button>
        }
      />
      {!embedded && (
        <nav aria-label="MCP 管理" className="ui-tabs-underline skill-tabs mb-4">
          <Link to="/mcp" aria-current={!installed ? "page" : undefined} onClick={() => setQuery("")}>
            MCP 市场
          </Link>
          <Link to="/mcp?tab=installed" aria-current={installed ? "page" : undefined} onClick={() => setQuery("")}>
            已安装
          </Link>
        </nav>
      )}
      <section className="skill-market">
        {!embedded && (
          <div className="skill-search">
            <Search size={16} strokeWidth={1.5} aria-hidden="true" />
            <Input
              type="search"
              aria-label="搜索 MCP"
              placeholder={installed ? "搜索已安装的 MCP" : "搜索 MCP 服务"}
              value={query}
              maxLength={128}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
        )}
        {servers.error && <ErrorBanner message={servers.error} onRetry={servers.reload} />}
        {issue && <ErrorBanner message={issue} />}
        {installed && tools.error && <ErrorBanner message={tools.error} onRetry={tools.reload} />}
        {servers.loading && !servers.data && <LoadingRows rows={3} />}
        {servers.data && !installed && (
          <div className="skill-directory">
            {items.map((item) => {
              const added = servers.data?.find((s) => matches(s, item));
              return (
                <article className="skill-row" key={item.name} aria-label={item.name}>
                  <div className="skill-copy">
                    <h2>
                      {item.source ? (
                        <a href={item.source} target="_blank" rel="noreferrer">
                          {item.name}
                        </a>
                      ) : (
                        item.name
                      )}
                    </h2>
                    <p>{item.summary}</p>
                    <small>{item.service ? `${PRODUCT_NAME} · 本机运行` : item.url}</small>
                  </div>
                  {added ? (
                    <Link className="up-link shrink-0" to="/mcp?tab=installed" onClick={() => setQuery("")}>
                      已安装
                    </Link>
                  ) : (
                    <Button
                      size="sm"
                      loading={installing === item.name}
                      disabled={locked}
                      onClick={() => void install(item)}
                    >
                      安装
                    </Button>
                  )}
                </article>
              );
            })}
          </div>
        )}
        {servers.data && installed && (
          <div className="skill-directory">
            {list.map((server) => {
              const builtin = server.command === "wency-mcp" && !!desktop?.local;
              const editable = server.transport === "http" || allowCommand;
              const children = tools.data?.filter((t) => t.server_id === server.id) ?? [];
              return (
                <article className="skill-row" key={server.id} aria-label={server.name}>
                  <div className="skill-copy">
                    <h2>{server.name}</h2>
                    <small>{builtin ? `${PRODUCT_NAME} · 本机运行` : server.url || server.command}</small>
                    <small role="status">
                      <StatusDot state={!server.enabled ? "idle" : server.connected ? "success" : "danger"} />
                      {!server.enabled
                        ? "已停用"
                        : server.connected
                        ? "已连接 · " + server.tool_count + " 个工具"
                        : "连接失败，请检查" +
                          (server.transport === "http" ? "地址和认证" : "命令和依赖") +
                          "后重试"}
                    </small>
                    {server.enabled && server.connected && !!children.length && (
                      <details>
                        <summary className="cursor-pointer text-meta text-ink-muted">查看工具</summary>
                        {children.map((t) => (
                          <p key={t.exposed_name} className="text-meta">
                            <strong>{t.name}</strong>{" "}{t.description}
                          </p>
                        ))}
                      </details>
                    )}
                  </div>
                  <div className="skill-buttons">
                    {editable && (
                      <>
                        {server.enabled && (
                          <Button
                            variant="ghost"
                            size="sm"
                            disabled={locked}
                            loading={refreshingId === server.id}
                            onClick={() => void refreshServer(server)}
                          >
                            {server.connected ? "刷新工具" : "重试"}
                          </Button>
                        )}
                        {!builtin && (
                          <Button variant="ghost" size="sm" disabled={locked} onClick={() => setEditor(server)}>
                            编辑
                          </Button>
                        )}
                        <Button
                          size="sm"
                          disabled={locked}
                          loading={togglingId === server.id}
                          onClick={() => void toggle(server)}
                        >
                          {server.enabled ? "停用" : "启用"}
                        </Button>
                      </>
                    )}
                    <Button variant="ghost" size="sm" disabled={locked} onClick={() => setDeleteTarget(server)}>
                      卸载
                    </Button>
                  </div>
                </article>
              );
            })}
          </div>
        )}
        {servers.data && !(installed ? list : items).length && (
          <p className="skill-empty" role="status">
            {query.trim() ? "未找到匹配的 MCP 服务" : "从 MCP 市场安装，或添加自己的服务。"}
          </p>
        )}
      </section>
      {editor && (
        <McpDialog server={editor === "new" ? undefined : editor} onClose={() => setEditor(null)} onSaved={saved} />
      )}

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={remove}
        title="卸载 MCP 服务？"
        message={
          <>
            <strong className="font-semibold text-ink">{deleteTarget?.name}</strong>{" "}
            及其工具将移除，已配置的凭证会保留。
          </>
        }
        confirmLabel="卸载"
        danger
        loading={busy}
      />
    </div>
  );
}
