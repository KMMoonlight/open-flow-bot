import { useState } from "react";
import { McpDialog } from "./McpDialog";
import { StatusDot } from "@/components/primitives";
import {
  Boxes,
  Cable,
  Plus,
  RefreshCw,
  Server,
  Terminal,
  Trash2,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  LoadingRows,
  PageHeader,
  useToast,
} from "@/components/ui";
import type { McpServer, McpTool } from "@/types";

export function McpPage({ title = "MCP 服务", embedded = false }: { title?: string; embedded?: boolean }) {
  const auth = useAuth();
  const token = auth.token!;
  const toast = useToast();
  const [editor, setEditor] = useState<McpServer | "new" | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<McpServer | null>(null);
  const [refreshingId, setRefreshingId] = useState<string | null>(null);
  const [togglingId, setTogglingId] = useState<string | null>(null);
  useDocumentTitle(embedded ? "服务与凭证" : title);

  const servers = useAsync(
    () => api.get<McpServer[]>("/v1/mcp/servers", token),
    [token],
  );
  const tools = useAsync(
    () => api.get<McpTool[]>("/v1/mcp/tools", token),
    [token],
  );

  function saved(server: McpServer) {
    setEditor(null);
    const current = servers.data ?? [];
    servers.setData(current.some(item => item.id === server.id)
      ? current.map(item => item.id === server.id ? server : item)
      : [server, ...current]);
    tools.reload();
    if (!servers.data) servers.reload();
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
      const result = await api.post<{ tools: McpTool[] }>(
        `/v1/mcp/servers/${server.id}/refresh`,
        token,
      );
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
      toast.push("MCP 服务已删除");
      setDeleteTarget(null);
      servers.reload();
      tools.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        level={embedded ? 2 : 1}
        title={title}
        actions={
          <Button
            variant="primary"
            icon={Plus}
            onClick={() => setEditor("new")}
          >
            添加服务
          </Button>
        }
      />

      <div className="grid gap-3 xl:grid-cols-[1.15fr_1fr]">
        <Card className="overflow-hidden">
          <CardHeader
            title={`服务列表 · ${servers.data?.length ?? 0}`}
          />
          {servers.error ? (
            <div className="p-4">
              <ErrorBanner message={servers.error} onRetry={servers.reload} />
            </div>
          ) : servers.loading ? (
            <LoadingRows rows={4} columns={3} />
          ) : !servers.data?.length ? (
            <EmptyState icon={Server} title="连接第一个 MCP 服务" />
          ) : (
            <div className="divide-y divide-hairline">
              {servers.data.map((server) => (
                <article key={server.id} aria-label={server.name} className="flex flex-wrap items-center gap-x-3 px-4 py-3">
                  <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-canvas text-ink-muted">
                    {server.transport === "stdio" ? <Terminal size={16} strokeWidth={1.5} /> : <Cable size={16} strokeWidth={1.5} />}
                  </span>
                  <div className="min-w-0 flex-1 basis-40">
                    <h3 className="truncate font-semibold text-ink">{server.name}</h3>
                    <div className="truncate text-meta text-ink-muted">
                      {server.transport === "stdio" ? server.command : server.url}
                    </div>
                    <div className="mt-1 flex items-center gap-2 text-meta" role="status">
                      <StatusDot state={!server.enabled ? "idle" : server.connected ? "success" : "danger"} />
                      {!server.enabled ? "已停用" : server.connected
                        ? `已连接 · ${server.tool_count} 个工具`
                        : "连接失败"}
                    </div>
                  </div>
                  <div className="ml-auto flex items-center gap-1">
                    {(server.transport === "http" || auth.me?.user.role === "admin") && <>
                      {server.enabled && <Button variant="ghost" icon={RefreshCw}
                        aria-label={server.connected ? "刷新工具" : "重试连接"}
                        title={server.connected ? "刷新工具" : "重试连接"}
                        className="min-w-11 px-2!" disabled={!!refreshingId || togglingId === server.id}
                        loading={refreshingId === server.id} onClick={() => refreshServer(server)}>
                        {!server.connected && "重试"}
                      </Button>}
                      <Button variant="ghost" className="px-2!" disabled={refreshingId === server.id || togglingId === server.id}
                        onClick={() => setEditor(server)}>编辑</Button>
                      <Button variant="ghost" className="px-2!" loading={togglingId === server.id}
                        disabled={!!togglingId || refreshingId === server.id} onClick={() => toggle(server)}>
                        {server.enabled ? "停用" : "启用"}
                      </Button>
                    </>}
                    <Button variant="ghost" icon={Trash2} className="min-w-11 px-2!" aria-label="删除" title="删除"
                      disabled={refreshingId === server.id || togglingId === server.id}
                      onClick={() => setDeleteTarget(server)} />
                  </div>
                  {server.enabled && !server.connected && (
                    <p className="w-full text-meta text-ink-muted">
                      {server.transport === "stdio" ? "请检查工作空间中的命令、路径和凭证。" : "请核对服务地址和认证设置后重试。"}
                    </p>
                  )}
                </article>
              ))}
            </div>
          )}
        </Card>

        <Card className="overflow-hidden">
          <CardHeader
            title={`工具目录 · ${tools.data?.length ?? 0}`}
            action={
              <Button
                variant="ghost"
                icon={RefreshCw}
                onClick={tools.reload}
                loading={tools.loading}
              >
                刷新
              </Button>
            }
          />
          {tools.error ? (
            <div className="p-4">
              <ErrorBanner message={tools.error} onRetry={tools.reload} />
            </div>
          ) : tools.loading ? (
            <LoadingRows rows={5} columns={2} />
          ) : !tools.data?.length ? (
            <EmptyState icon={Boxes} title="工具列表为空" />
          ) : (
            <div className="max-h-[640px] divide-y divide-hairline overflow-y-auto">
              {tools.data.map((tool) => (
                <div key={`${tool.server_id}-${tool.name}`} className="px-3 py-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <span title={tool.exposed_name} className="code max-w-full whitespace-normal! [overflow-wrap:anywhere]">{tool.name}</span>
                    <Badge tone="neutral">{tool.server_name}</Badge>
                    {tool.description ? (
                      <span className="line-clamp-1 text-[12px] text-ink-faint">
                        {tool.description}
                      </span>
                    ) : null}
                  </div>
                </div>
              ))}
            </div>
          )}
        </Card>
      </div>

      {editor && <McpDialog server={editor === "new" ? undefined : editor} onClose={() => setEditor(null)} onSaved={saved} />}

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={remove}
        title="删除 MCP 服务？"
        message={
          <>
            <strong className="font-semibold text-ink">{deleteTarget?.name}</strong>{" "}
            及其工具将移除，已配置的凭证会保留。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}
