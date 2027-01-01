import { tr } from "@/i18n";
import { useState } from "react";
import { Link } from "react-router-dom";
import {
  Activity,
  ArrowLeft,
  FlaskConical,
  Plus,
  RefreshCw,
  ScrollText,
  Trash2,
  Webhook as WebhookIcon,
  Wrench,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate } from "@/api";
import { useAsync } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
  PageHeader,
  Select,
  Toggle,
  useToast,
} from "@/components/ui";
import type { HookDelivery, LifecycleHook } from "@/types";

const EVENTS = [
  "pre_tool_call",
  "post_tool_call",
  "pre_llm_call",
  "post_llm_call",
  "pre_command",
  "pre_verify",
  "transform_tool_result",
  "transform_terminal_output",
  "transform_llm_output",
  "transform_api_error_classification",
  "pre_api_request",
  "post_api_request",
  "api_request_error",
  "pre_auxiliary_call",
  "post_auxiliary_call",
  "on_stream_start",
  "on_stream_end",
  "post_compaction",
  "agent_loop_stopped",
  "on_session_start",
  "on_session_end",
  "on_session_finalize",
  "on_session_reset",
  "on_session_delete",
  "on_skill_lifecycle",
  "pre_approval_request",
  "post_approval_response",
  "subagent_start",
  "subagent_stop",
  "on_human_input_request",
  "on_human_input_resolved",
];

interface HookDraft {
  name: string;
  kind: "shell" | "webhook";
  events: string[];
  enabled: boolean;
  command: string;
  timeout_seconds: number;
  url: string;
  secret: string;
  headers: string;
}

function emptyDraft(): HookDraft {
  return {
    name: "",
    kind: "shell",
    events: [],
    enabled: true,
    command: "",
    timeout_seconds: 10,
    url: "",
    secret: "",
    headers: "",
  };
}

export function HooksPage() {
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();

  const hooks = useAsync(
    () => api.get<LifecycleHook[]>("/v1/lifecycle-hooks", token),
    [token],
  );

  const [draft, setDraft] = useState<HookDraft | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<LifecycleHook | null>(null);
  const [deliveries, setDeliveries] = useState<{
    hook: LifecycleHook;
    rows: HookDelivery[];
  } | null>(null);

  function startCreate() {
    setEditingId(null);
    setDraft(emptyDraft());
  }

  function startEdit(hook: LifecycleHook) {
    setEditingId(hook.id);
    setDraft({
      name: hook.name,
      kind: hook.kind === "webhook" ? "webhook" : "shell",
      events: hook.events,
      enabled: hook.enabled,
      command: String((hook.config.command as string) ?? ""),
      timeout_seconds: Number((hook.config.timeout_seconds as number) ?? 10),
      url: String((hook.config.url as string) ?? ""),
      secret: "",
      headers: "",
    });
  }

  function toggleEvent(event: string) {
    setDraft((current) => {
      if (!current) return current;
      const events = current.events.includes(event)
        ? current.events.filter((item) => item !== event)
        : [...current.events, event];
      return { ...current, events };
    });
  }

  function parseHeaders(text: string): Record<string, string> {
    const headers: Record<string, string> = {};
    for (const line of text.split("\n")) {
      const index = line.indexOf(":");
      if (index <= 0) continue;
      const key = line.slice(0, index).trim();
      const value = line.slice(index + 1).trim();
      if (key) headers[key] = value;
    }
    return headers;
  }

  async function save() {
    if (!draft) return;
    setBusy(true);
    const payload: Record<string, unknown> = {
      name: draft.name.trim(),
      events: draft.events,
      enabled: draft.enabled,
    };
    if (draft.kind === "shell") {
      payload.command = draft.command;
      payload.timeout_seconds = draft.timeout_seconds;
    } else {
      payload.url = draft.url.trim();
      if (draft.secret.trim()) payload.secret = draft.secret.trim();
      const headers = parseHeaders(draft.headers);
      if (Object.keys(headers).length) payload.headers = headers;
    }
    try {
      if (editingId) {
        await api.patch(`/v1/lifecycle-hooks/${editingId}`, token, payload);
      } else {
        await api.post("/v1/lifecycle-hooks", token, {
          ...payload,
          kind: draft.kind,
        });
      }
      setDraft(null);
      hooks.reload();
      toast.push(editingId ? tr("钩子已更新") : tr("钩子已创建"));
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function toggle(hook: LifecycleHook) {
    try {
      await api.patch(`/v1/lifecycle-hooks/${hook.id}`, token, {
        enabled: !hook.enabled,
      });
      hooks.reload();
    } catch (error) {
      toast.push(errorMessage(error), "error");
    }
  }

  async function remove(hook: LifecycleHook) {
    setBusy(true);
    try {
      await api.delete(`/v1/lifecycle-hooks/${hook.id}`, token);
      setDeleteTarget(null);
      hooks.reload();
      toast.push(tr("钩子已删除"));
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function openDeliveries(hook: LifecycleHook) {
    try {
      const rows = await api.get<HookDelivery[]>(
        `/v1/lifecycle-hooks/${hook.id}/deliveries`,
        token,
      );
      setDeliveries({ hook, rows });
    } catch (error) {
      toast.push(errorMessage(error), "error");
    }
  }

  async function test(hook: LifecycleHook) {
    try {
      await api.post(`/v1/lifecycle-hooks/${hook.id}/test`, token, {});
      toast.push(tr("测试事件已触发，可在投递记录里查看结果"));
      if (deliveries?.hook.id === hook.id) openDeliveries(hook);
    } catch (error) {
      toast.push(errorMessage(error), "error");
    }
  }

  const rows = hooks.data ?? [];
  const canSave =
    draft &&
    draft.name.trim() &&
    draft.events.length > 0 &&
    (draft.kind === "shell" ? draft.command.trim() : draft.url.trim());

  return (
    <div className="animate-fade-up">
      <Link to="/settings" replace className="app-link inline-flex min-h-11 items-center gap-1">
        <ArrowLeft size={16} strokeWidth={1.5} aria-hidden="true" />
        {tr("开发者选项")}
      </Link>
      <PageHeader
        title={tr("自动化钩子")}
        actions={
          <>
            <Button
              variant="utility"
              icon={RefreshCw}
              onClick={hooks.reload}
              loading={hooks.loading}
            >
              {tr("刷新")}
            </Button>
            <Button variant="primary" icon={Plus} onClick={startCreate}>
              {tr("新建钩子")}
            </Button>
          </>
        }
      />

      {hooks.error ? (
        <ErrorBanner message={hooks.error} onRetry={hooks.reload} />
      ) : (
        <Card className="overflow-hidden">
          {hooks.loading ? (
            <LoadingRows rows={4} columns={5} />
          ) : !rows.length ? (
            <EmptyState
              icon={Activity}
              title={tr("添加自动化钩子")}
              description={tr("监听助手执行事件（工具调用前后、会话起止、后台协作等），执行命令或回调 HTTP 接口")}
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell mobile-cards">
                <thead>
                  <tr>
                    <th>{tr("钩子")}</th>
                    <th>{tr("事件")}</th>
                    <th>{tr("状态")}</th>
                    <th className="hidden lg:table-cell">{tr("更新时间")}</th>
                    <th className="w-[260px]">{tr("操作")}</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((hook) => (
                    <tr key={hook.id}>
                      <td data-label={tr("钩子")}>
                        <div className="flex items-center gap-2 font-semibold text-ink">
                          {hook.kind === "shell" ? (
                            <Wrench size={16} strokeWidth={1.5} className="text-ink-muted" />
                          ) : (
                            <WebhookIcon size={16} strokeWidth={1.5} className="text-ink-muted" />
                          )}
                          {hook.name}
                        </div>
                        <div className="font-mono text-[12px] text-ink-faint">
                          {hook.kind === "shell"
                            ? String((hook.config.command as string) ?? "")
                            : String((hook.config.url as string) ?? "")}
                        </div>
                      </td>
                      <td data-label={tr("事件")}>
                        <div className="flex flex-wrap gap-1">
                          {hook.events.slice(0, 3).map((event) => (
                            <Badge key={event} tone="neutral">
                              {event}
                            </Badge>
                          ))}
                          {hook.events.length > 3 ? (
                            <Badge tone="blue">+{hook.events.length - 3}</Badge>
                          ) : null}
                          {hook.has_secret ? (
                            <Badge tone="purple">{tr("签名")}</Badge>
                          ) : null}
                        </div>
                      </td>
                      <td data-label={tr("状态")}>
                        <Toggle
                          checked={hook.enabled}
                          onChange={() => toggle(hook)}
                        />
                      </td>
                      <td data-label={tr("更新时间")} className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatDate(hook.updated_at)}
                      </td>
                      <td data-label={tr("操作")}>
                        <div className="flex flex-wrap items-center gap-1">
                          <button
                            type="button"
                            onClick={() => startEdit(hook)}
                            className="btn btn-ghost h-8 px-2 text-[13px]"
                          >
                            {tr("编辑")}
                          </button>
                          <button
                            type="button"
                            onClick={() => openDeliveries(hook)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                          >
                            <ScrollText size={16} strokeWidth={1.5} />
                            {tr("记录")}
                          </button>
                          <button
                            type="button"
                            onClick={() => test(hook)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                          >
                            <FlaskConical size={16} strokeWidth={1.5} />
                            {tr("测试")}
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(hook)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px] text-danger"
                          >
                            <Trash2 size={16} strokeWidth={1.5} />
                            {tr("删除")}
                          </button>
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      )}

      <Modal
        open={draft !== null}
        onClose={() => setDraft(null)}
        title={editingId ? tr("编辑钩子") : tr("新建钩子")}
        width="max-w-2xl"
        footer={
          <>
            <Button variant="ghost" onClick={() => setDraft(null)}>
              {tr("取消")}
            </Button>
            <Button
              variant="primary"
              onClick={save}
              loading={busy}
              disabled={!canSave}
            >
              {tr("保存")}
            </Button>
          </>
        }
      >
        {draft ? (
          <div className="space-y-3">
            <Field label={tr("名称")}>
              <Input
                value={draft.name}
                onChange={(event) =>
                  setDraft({ ...draft, name: event.target.value })
                }
                placeholder={tr("例如：审计工具调用")}
                maxLength={100}
              />
            </Field>
            <Field label={tr("类型")}>
              <Select
                value={draft.kind}
                onChange={(event) =>
                  setDraft({
                    ...draft,
                    kind: event.target.value as "shell" | "webhook",
                  })
                }
                disabled={Boolean(editingId)}
              >
                <option value="shell">{tr("shell 命令")}</option>
                <option value="webhook">{tr("HTTP 回调")}</option>
              </Select>
            </Field>
            {draft.kind === "shell" ? (
              <>
                <Field label={tr("命令")}>
                  <Input
                    value={draft.command}
                    onChange={(event) =>
                      setDraft({ ...draft, command: event.target.value })
                    }
                    placeholder={tr("例如：./scripts/on-tool.sh")}
                  />
                </Field>
                <Field label={tr("超时（秒）")}>
                  <Input
                    type="number"
                    min={1}
                    max={600}
                    value={draft.timeout_seconds}
                    onChange={(event) =>
                      setDraft({
                        ...draft,
                        timeout_seconds: Number(event.target.value),
                      })
                    }
                  />
                </Field>
              </>
            ) : (
              <>
                <Field label={tr("回调地址")}>
                  <Input
                    value={draft.url}
                    onChange={(event) =>
                      setDraft({ ...draft, url: event.target.value })
                    }
                    placeholder="https://example.com/hooks/open-flow-bot"
                  />
                </Field>
                <Field label={tr("签名密钥（可选）")}>
                  <Input
                    type="password"
                    value={draft.secret}
                    onChange={(event) =>
                      setDraft({ ...draft, secret: event.target.value })
                    }
                    placeholder={
                      editingId ? tr("留空沿用当前值") : tr("用于 HMAC 签名校验")
                    }
                    autoComplete="new-password"
                  />
                </Field>
                <Field label={tr("请求头（每行 Key: Value）")}>
                  <textarea
                    className="input min-h-[72px] font-mono text-[12px]"
                    value={draft.headers}
                    onChange={(event) =>
                      setDraft({ ...draft, headers: event.target.value })
                    }
                    placeholder="X-Env: prod"
                  />
                </Field>
              </>
            )}
            <div>
              <div className="label mb-2">{tr("监听事件")}</div>
              <div className="max-h-56 overflow-auto rounded-lg border border-hairline p-2">
                <div className="grid gap-1 sm:grid-cols-2">
                  {EVENTS.map((event) => (
                    <label
                      key={event}
                      className="flex cursor-pointer items-center gap-2 rounded px-1 py-0.5 font-mono text-[12px] text-ink-muted hover:bg-canvas"
                    >
                      <input
                        type="checkbox"
                        checked={draft.events.includes(event)}
                        onChange={() => toggleEvent(event)}
                      />
                      {event}
                    </label>
                  ))}
                </div>
              </div>
            </div>
            <label className="flex items-center gap-2 text-[13px] text-ink-secondary">
              <Toggle
                checked={draft.enabled}
                onChange={(next) => setDraft({ ...draft, enabled: next })}
              />
              {tr("启用")}
            </label>
          </div>
        ) : null}
      </Modal>

      <Modal
        open={Boolean(deliveries)}
        onClose={() => setDeliveries(null)}
        title={deliveries ? tr("投递记录 · {0}", deliveries.hook.name) : tr("投递记录")}
        width="max-w-3xl"
        footer={
          <>
            <Button
              variant="utility"
              onClick={() => deliveries && openDeliveries(deliveries.hook)}
            >
              {tr("刷新")}
            </Button>
            <Button variant="primary" onClick={() => setDeliveries(null)}>
              {tr("关闭")}
            </Button>
          </>
        }
      >
        {deliveries ? (
          deliveries.rows.length ? (
            <div className="max-h-[55vh] overflow-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th>{tr("事件")}</th>
                    <th>{tr("状态")}</th>
                    <th>{tr("耗时")}</th>
                    <th>{tr("时间")}</th>
                  </tr>
                </thead>
                <tbody>
                  {deliveries.rows.map((row) => (
                    <tr key={row.id}>
                      <td className="font-mono text-[12px] text-ink">{row.event}</td>
                      <td>
                        <Badge
                          tone={row.status === "ok" ? "green" : "red"}
                        >
                          {row.status}
                          {row.response_code ? ` ${row.response_code}` : ""}
                        </Badge>
                        {row.error ? (
                          <div className="mt-1 text-[12px] text-danger">
                            {row.error}
                          </div>
                        ) : null}
                      </td>
                      <td className="whitespace-nowrap text-[12px] text-ink-muted">
                        {row.duration_ms} ms
                      </td>
                      <td className="whitespace-nowrap text-[12px] text-ink-faint">
                        {formatDate(row.created_at)}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <EmptyState icon={ScrollText} title={tr("投递记录为空")} />
          )
        ) : null}
      </Modal>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={() => deleteTarget && remove(deleteTarget)}
        title={tr("删除钩子？")}
        message={
          <>
            {tr("钩子")}{" "}
            <strong className="font-semibold text-ink">{deleteTarget?.name}</strong>{" "}
            {tr("将被删除，相关事件的触发规则同时移除。")}
          </>
        }
        confirmLabel={tr("删除")}
        danger
        loading={busy}
      />
    </div>
  );
}
