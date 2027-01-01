import { tr } from "@/i18n";
import { PRODUCT_NAME } from "@/brand";
import { useState } from "react";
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

export function McpPage({ title = "MCP", embedded = false }: { title?: string; embedded?: boolean }) {
  const auth = useAuth();
  const [query, setQuery] = useState("");
  const allowCommand = !!desktop?.local || auth.me?.user.role === "admin";
  const token = auth.token!;
  const toast = useToast();
  const [editor, setEditor] = useState<McpServer | "new" | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<McpServer | null>(null);
  const [refreshingId, setRefreshingId] = useState<string | null>(null);
  const [togglingId, setTogglingId] = useState<string | null>(null);
  useDocumentTitle(embedded ? tr("服务与凭证") : title);

  const servers = useAsync((signal) => api.get<McpServer[]>("/v1/mcp/servers", token, undefined, signal), [token]);
  const tools = useAsync((signal) => api.get<McpTool[]>("/v1/mcp/tools", token, undefined, signal), [token]);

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
      toast.push(tr("{0} 已加载 {1} 个工具", server.name, result.tools.length));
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
      toast.push(tr("MCP 服务已卸载"));
      setDeleteTarget(null);
      servers.reload();
      tools.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  const keyword = query.trim().toLowerCase();
  const list = (servers.data ?? []).filter((s) =>
    [s.name, s.url, s.command].some((value) => value?.toLowerCase().includes(keyword))
  );
  const locked = !!(togglingId || refreshingId || busy || servers.loading);

  return (
    <div className="animate-fade-up">
      <PageHeader
        title={title}
        level={embedded ? 2 : 1}
        actions={
          <Button icon={Plus} disabled={locked} onClick={() => setEditor("new")}>
            {tr("添加服务")}
          </Button>
        }
      />
      <section className="skill-market">
        {!embedded && !!servers.data?.length && (
          <div className="skill-search">
            <Search size={16} strokeWidth={1.5} aria-hidden="true" />
            <Input
              type="search"
              aria-label={tr("搜索 MCP")}
              placeholder={tr("搜索 MCP 服务")}
              value={query}
              maxLength={128}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
        )}
        {servers.error && <ErrorBanner message={servers.error} onRetry={servers.reload} />}
        {tools.error && <ErrorBanner message={tools.error} onRetry={tools.reload} />}
        {servers.loading && !servers.data && <LoadingRows rows={3} />}
        {list.length > 0 && (
          <div className="skill-directory">
            {list.map((server) => {
              const builtin = server.command === "wency-mcp" && !!desktop?.local;
              const editable = server.transport === "http" || allowCommand;
              const children = tools.data?.filter((t) => t.server_id === server.id) ?? [];
              return (
                <article className="skill-row" key={server.id} aria-label={server.name}>
                  <div className="skill-copy">
                    <h2>{server.name}</h2>
                    <small>{builtin ? tr("{0} · 本机运行", PRODUCT_NAME) : server.url || server.command}</small>
                    <small role="status">
                      <StatusDot state={!server.enabled ? "idle" : server.connected ? "success" : "danger"} />
                      {!server.enabled
                        ? tr("已停用")
                        : server.connected
                        ? tr("已连接 · {0} 个工具", server.tool_count)
                        : tr("连接失败，请检查") +
                          (server.transport === "http" ? tr("地址和认证") : tr("命令和依赖")) +
                          tr("后重试")}
                    </small>
                    {server.enabled && server.connected && !!children.length && (
                      <details>
                        <summary className="cursor-pointer text-meta text-ink-muted">{tr("查看工具")}</summary>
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
                            {server.connected ? tr("刷新工具") : tr("重试")}
                          </Button>
                        )}
                        {!builtin && (
                          <Button variant="ghost" size="sm" disabled={locked} onClick={() => setEditor(server)}>
                            {tr("编辑")}
                          </Button>
                        )}
                        <Button
                          size="sm"
                          disabled={locked}
                          loading={togglingId === server.id}
                          onClick={() => void toggle(server)}
                        >
                          {server.enabled ? tr("停用") : tr("启用")}
                        </Button>
                      </>
                    )}
                    <Button variant="ghost" size="sm" disabled={locked} onClick={() => setDeleteTarget(server)}>
                      {tr("卸载")}
                    </Button>
                  </div>
                </article>
              );
            })}
          </div>
        )}
        {servers.data && !list.length && (
          <p className="skill-empty" role="status">
            {servers.data.length ? tr("未找到匹配的 MCP 服务") : tr("尚未添加 MCP 服务")}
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
        title={tr("卸载 MCP 服务？")}
        message={
          <>
            <strong className="font-semibold text-ink">{deleteTarget?.name}</strong>{" "}
            {tr("及其工具将移除，已配置的凭证会保留。")}
          </>
        }
        confirmLabel={tr("卸载")}
        danger
        loading={busy}
      />
    </div>
  );
}
