import { useMemo, useState, type FormEvent } from "react";
import {
  Boxes,
  Cable,
  Plus,
  RefreshCw,
  Server,
  Terminal,
  Trash2,
  Wrench,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
  PageHeader,
  Select,
  useToast,
} from "@/components/ui";
import type { McpServer, McpTool } from "@/types";

interface McpForm {
  name: string;
  transport: "http" | "stdio";
  url: string;
  command: string;
  args: string;
  auth_type: "header" | "oauth";
  auth_header: string;
  auth_secret: string;
  oauth_token_url: string;
  oauth_client_id: string;
  oauth_client_secret: string;
  oauth_refresh_token: string;
  oauth_scope: string;
  oauth_token_auth: "body" | "basic";
  enabled: boolean;
}

const emptyForm: McpForm = {
  name: "",
  transport: "http",
  url: "",
  command: "",
  args: "",
  auth_type: "header",
  auth_header: "Authorization",
  auth_secret: "",
  oauth_token_url: "",
  oauth_client_id: "",
  oauth_client_secret: "",
  oauth_refresh_token: "",
  oauth_scope: "",
  oauth_token_auth: "body",
  enabled: true,
};

export function McpPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const [creating, setCreating] = useState(false);
  const [form, setForm] = useState<McpForm>(emptyForm);
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<McpServer | null>(null);
  const [refreshingId, setRefreshingId] = useState<string | null>(null);
  useDocumentTitle("MCP 服务");

  const servers = useAsync(
    () => api.get<McpServer[]>("/v1/mcp/servers", token),
    [token],
  );
  const tools = useAsync(
    () => api.get<McpTool[]>("/v1/mcp/tools", token),
    [token],
  );

  const toolsByServer = useMemo(() => {
    const map = new Map<string, McpTool[]>();
    for (const tool of tools.data ?? []) {
      const list = map.get(tool.server_id) ?? [];
      list.push(tool);
      map.set(tool.server_id, list);
    }
    return map;
  }, [tools.data]);

  async function create(event: FormEvent) {
    event.preventDefault();
    setFormError(null);
    if (!form.name.trim()) {
      setFormError("名称不能为空");
      return;
    }
    if (form.transport === "http" && !form.url.trim()) {
      setFormError("HTTP transport 需要 url");
      return;
    }
    if (form.transport === "stdio" && !form.command.trim()) {
      setFormError("stdio transport 需要 command");
      return;
    }
    if (
      form.transport === "http" &&
      form.auth_type === "oauth" &&
      (!form.oauth_token_url.trim() || !form.oauth_client_id.trim())
    ) {
      setFormError("OAuth 需要 token URL 与 client id");
      return;
    }
    const oauth = form.transport === "http" && form.auth_type === "oauth";
    setBusy(true);
    try {
      await api.post<McpServer>("/v1/mcp/servers", token, {
        name: form.name.trim(),
        url: form.transport === "http" ? form.url.trim() : undefined,
        command: form.transport === "stdio" ? form.command.trim() : undefined,
        args: form.args
          .split(/\s+/)
          .map((value) => value.trim())
          .filter(Boolean),
        auth_type: form.transport === "http" ? form.auth_type : "header",
        auth_header:
          form.auth_type === "header" && form.auth_header.trim()
            ? form.auth_header.trim()
            : undefined,
        auth_secret:
          form.transport === "http" && form.auth_type === "header"
            ? form.auth_secret.trim() || undefined
            : undefined,
        oauth_token_url: oauth ? form.oauth_token_url.trim() : undefined,
        oauth_client_id: oauth ? form.oauth_client_id.trim() : undefined,
        oauth_client_secret: oauth
          ? form.oauth_client_secret.trim() || undefined
          : undefined,
        oauth_refresh_token: oauth
          ? form.oauth_refresh_token.trim() || undefined
          : undefined,
        oauth_scope: oauth ? form.oauth_scope.trim() || undefined : undefined,
        oauth_token_auth: oauth ? form.oauth_token_auth : undefined,
        enabled: form.enabled,
      });
      toast.push("MCP server 已添加");
      setCreating(false);
      setForm(emptyForm);
      servers.reload();
      tools.reload();
    } catch (caught) {
      setFormError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function toggle(server: McpServer) {
    try {
      await api.patch<McpServer>(`/v1/mcp/servers/${server.id}`, token, {
        enabled: !server.enabled,
      });
      toast.push(server.enabled ? "MCP server 已停用" : "MCP server 已启用");
      servers.reload();
      tools.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  async function refreshServer(server: McpServer) {
    setRefreshingId(server.id);
    try {
      const result = await api.post<{ tools: McpTool[] }>(
        `/v1/mcp/servers/${server.id}/refresh`,
        token,
      );
      toast.push(`${server.name}：已加载 ${result.tools.length} 个工具`);
      servers.reload();
      tools.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setRefreshingId(null);
    }
  }

  async function remove() {
    if (!deleteTarget) return;
    setBusy(true);
    try {
      await api.delete(`/v1/mcp/servers/${deleteTarget.id}`, token);
      toast.push("MCP server 已删除");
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
        eyebrow="Knowledge & tools"
        title="MCP 服务"
        description="连接 HTTP 或 stdio MCP server。工具默认延迟加载，模型通过 tool_search / tool_describe 发现。"
        actions={
          <Button
            variant="primary"
            icon={Plus}
            onClick={() => {
              setForm(emptyForm);
              setFormError(null);
              setCreating(true);
            }}
          >
            添加服务
          </Button>
        }
      />

      <div className="grid gap-5 xl:grid-cols-[1.15fr_1fr]">
        <Card className="overflow-hidden">
          <CardHeader
            title="已连接的服务"
            description={`${servers.data?.length ?? 0} 个 server · ${tools.data?.length ?? 0} 个工具`}
          />
          {servers.error ? (
            <div className="p-4">
              <ErrorBanner message={servers.error} onRetry={servers.reload} />
            </div>
          ) : servers.loading ? (
            <LoadingRows rows={4} columns={3} />
          ) : !servers.data?.length ? (
            <EmptyState
              icon={Server}
              title="还没有 MCP server"
              description="添加一个 HTTP 端点或 stdio 命令，让模型可以调用外部工具。"
              action={
                <Button
                  variant="primary"
                  icon={Plus}
                  onClick={() => setCreating(true)}
                >
                  添加服务
                </Button>
              }
            />
          ) : (
            <div className="divide-y divide-hairline">
              {servers.data.map((server) => (
                <div key={server.id} className="p-4">
                  <div className="flex items-start gap-3">
                    <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-canvas">
                      {server.transport === "stdio" ? (
                        <Terminal size={15} className="text-ink-muted" />
                      ) : (
                        <Cable size={15} className="text-ink-muted" />
                      )}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-semibold text-ink">
                          {server.name}
                        </span>
                        <Badge tone={server.enabled ? "green" : "neutral"}>
                          {server.enabled ? "enabled" : "disabled"}
                        </Badge>
                        <Badge tone="neutral">{server.transport}</Badge>
                        <Badge tone="blue">
                          <Wrench size={10} />
                          {toolsByServer.get(server.id)?.length ??
                            server.tool_count}{" "}
                          tools
                        </Badge>
                        {server.auth_type === "oauth" ? (
                          <Badge tone="purple">oauth</Badge>
                        ) : null}
                      </div>
                      <div className="mt-1 truncate text-[11px] text-ink-faint">
                        {server.transport === "stdio"
                          ? [server.command, ...server.args].filter(Boolean).join(" ")
                          : server.url}
                      </div>
                      <div className="mt-0.5 text-[10px] text-ink-faint">
                        更新于 {formatDate(server.updated_at)}
                      </div>
                    </div>
                    <div className="flex shrink-0 items-center gap-1">
                      <button
                        type="button"
                        onClick={() => refreshServer(server)}
                        disabled={!server.enabled || refreshingId === server.id}
                        className="btn btn-ghost h-8 w-8 p-0 disabled:opacity-40"
                        title="刷新工具"
                      >
                        <RefreshCw
                          size={13}
                          className={
                            refreshingId === server.id ? "animate-spin" : ""
                          }
                        />
                      </button>
                      <button
                        type="button"
                        onClick={() => toggle(server)}
                        className="btn btn-ghost h-8 px-2 text-[12px]"
                      >
                        {server.enabled ? "停用" : "启用"}
                      </button>
                      <button
                        type="button"
                        onClick={() => setDeleteTarget(server)}
                        className="btn btn-ghost h-8 w-8 p-0 text-ink-faint"
                        title="删除"
                      >
                        <Trash2 size={13} />
                      </button>
                    </div>
                  </div>
                </div>
              ))}
            </div>
          )}
        </Card>

        <Card className="overflow-hidden">
          <CardHeader
            title="工具目录"
            description="模型通过渐进发现加载 schema"
            action={
              <Button
                variant="ghost"
                icon={RefreshCw}
                onClick={tools.reload}
                loading={tools.loading}
              >
                重新加载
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
            <EmptyState
              icon={Boxes}
              title="没有发现工具"
              description="启用 server 后，在左侧服务行点击刷新图标拉取工具 schema。"
            />
          ) : (
            <div className="max-h-[640px] divide-y divide-hairline overflow-y-auto">
              {tools.data.map((tool) => (
                <div key={`${tool.server_id}-${tool.name}`} className="px-4 py-3">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="code">{tool.exposed_name}</span>
                    <Badge tone="neutral">{tool.server_name}</Badge>
                  </div>
                  <p className="mt-1 line-clamp-2 text-[12px] leading-relaxed text-ink-muted">
                    {tool.description || "没有描述"}
                  </p>
                </div>
              ))}
            </div>
          )}
        </Card>
      </div>

      <Modal
        open={creating}
        onClose={() => setCreating(false)}
        title="添加 MCP server"
        description="HTTP server 使用 URL；stdio server 使用命令与参数。"
        width="max-w-xl"
        footer={
          <>
            <Button variant="ghost" onClick={() => setCreating(false)} disabled={busy}>
              取消
            </Button>
            <Button variant="primary" onClick={create} loading={busy} type="submit">
              添加
            </Button>
          </>
        }
      >
        <form onSubmit={create} className="space-y-4">
          <Field label="名称">
            <Input
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              placeholder="filesystem"
              autoFocus
              required
            />
          </Field>
          <Field label="Transport">
            <Select
              value={form.transport}
              onChange={(event) => {
                const transport = event.target.value as McpForm["transport"];
                setForm({
                  ...form,
                  transport,
                  auth_type: transport === "stdio" ? "header" : form.auth_type,
                });
              }}
            >
              <option value="http">HTTP</option>
              <option value="stdio">stdio</option>
            </Select>
          </Field>
          {form.transport === "http" ? (
            <Field label="URL">
              <Input
                value={form.url}
                onChange={(event) => setForm({ ...form, url: event.target.value })}
                placeholder="https://mcp.example.com/mcp"
                required
              />
            </Field>
          ) : (
            <>
              <Field label="Command">
                <Input
                  value={form.command}
                  onChange={(event) =>
                    setForm({ ...form, command: event.target.value })
                  }
                  placeholder="npx"
                  className="font-mono"
                  required
                />
              </Field>
              <Field label="Args" hint="以空格分隔；含空格的值请使用 JSON 配置方式。">
                <Input
                  value={form.args}
                  onChange={(event) => setForm({ ...form, args: event.target.value })}
                  placeholder="-y @modelcontextprotocol/server-filesystem /workspace"
                  className="font-mono"
                />
              </Field>
            </>
          )}
          {form.transport === "http" ? (
            <>
              <div className="grid gap-3 sm:grid-cols-2">
                <Field label="认证类型">
                  <Select
                    value={form.auth_type}
                    onChange={(event) =>
                      setForm({
                        ...form,
                        auth_type: event.target.value as McpForm["auth_type"],
                      })
                    }
                  >
                    <option value="header">Header</option>
                    <option value="oauth">OAuth</option>
                  </Select>
                </Field>
                {form.auth_type === "header" ? (
                  <Field label="Header 名称">
                    <Input
                      value={form.auth_header}
                      onChange={(event) =>
                        setForm({ ...form, auth_header: event.target.value })
                      }
                      placeholder="Authorization"
                    />
                  </Field>
                ) : (
                  <Field label="Token 认证方式">
                    <Select
                      value={form.oauth_token_auth}
                      onChange={(event) =>
                        setForm({
                          ...form,
                          oauth_token_auth: event.target
                            .value as McpForm["oauth_token_auth"],
                        })
                      }
                    >
                      <option value="body">body（client_secret_post）</option>
                      <option value="basic">basic（client_secret_basic）</option>
                    </Select>
                  </Field>
                )}
              </div>
              {form.auth_type === "header" ? (
                <Field
                  label="凭证名称"
                  hint="服务器加密凭证库中的 secret 名称，不是明文。"
                >
                  <Input
                    value={form.auth_secret}
                    onChange={(event) =>
                      setForm({ ...form, auth_secret: event.target.value })
                    }
                    placeholder="mcp_token"
                  />
                </Field>
              ) : (
                <>
                  <div className="grid gap-3 sm:grid-cols-2">
                    <Field label="OAuth Token URL" hint="必须是 http(s) 地址。">
                      <Input
                        value={form.oauth_token_url}
                        onChange={(event) =>
                          setForm({
                            ...form,
                            oauth_token_url: event.target.value,
                          })
                        }
                        placeholder="https://auth.example.com/oauth/token"
                        required
                      />
                    </Field>
                    <Field label="Client ID">
                      <Input
                        value={form.oauth_client_id}
                        onChange={(event) =>
                          setForm({
                            ...form,
                            oauth_client_id: event.target.value,
                          })
                        }
                        placeholder="client_123"
                        required
                      />
                    </Field>
                  </div>
                  <div className="grid gap-3 sm:grid-cols-2">
                    <Field
                      label="Client Secret 名称"
                      hint="加密凭证库中的 secret 名称。"
                    >
                      <Input
                        value={form.oauth_client_secret}
                        onChange={(event) =>
                          setForm({
                            ...form,
                            oauth_client_secret: event.target.value,
                          })
                        }
                        placeholder="mcp_oauth_client_secret"
                      />
                    </Field>
                    <Field
                      label="Refresh Token 名称"
                      hint="留空时由 OAuth 流程写入。"
                    >
                      <Input
                        value={form.oauth_refresh_token}
                        onChange={(event) =>
                          setForm({
                            ...form,
                            oauth_refresh_token: event.target.value,
                          })
                        }
                        placeholder="mcp_oauth_refresh_token"
                      />
                    </Field>
                  </div>
                  <Field label="Scope">
                    <Input
                      value={form.oauth_scope}
                      onChange={(event) =>
                        setForm({ ...form, oauth_scope: event.target.value })
                      }
                      placeholder="read write"
                    />
                  </Field>
                </>
              )}
            </>
          ) : null}
          <label className="flex items-center gap-2 text-[13px] text-ink-muted">
            <input
              type="checkbox"
              checked={form.enabled}
              onChange={(event) =>
                setForm({ ...form, enabled: event.target.checked })
              }
              className="accent-[var(--color-primary)]"
            />
            创建后立即启用
          </label>
          {formError ? <ErrorBanner message={formError} /> : null}
        </form>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={remove}
        title="删除 MCP server？"
        message={
          <>
            <strong className="font-semibold text-ink">{deleteTarget?.name}</strong>{" "}
            及其工具会从模型中移除，已配置的凭证不会被删除。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}
