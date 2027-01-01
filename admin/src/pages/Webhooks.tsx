import { tr } from "@/i18n";
import { useState } from "react";
import {
  Copy,
  KeyRound,
  Pencil,
  Plus,
  RefreshCw,
  ScrollText,
  Trash2,
  Webhook as WebhookIcon,
} from "lucide-react";
import { useAuth } from "@/auth";
import { usePhoneLayout } from "@/usePhoneLayout";
import "./webhooks.css";
import { api, errorMessage, formatDate } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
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
  Textarea,
  Toggle,
  useToast,
} from "@/components/ui";
import type { Job, Webhook, WebhookDelivery } from "@/types";

interface Draft {
  event_name?: string;
  conversation_id?: string;
  name: string;
  prompt_template: string;
  job_id: string;
  enabled: boolean;
  signature_required: boolean;
}

function emptyDraft(): Draft {
  return {
    name: "",
    prompt_template: "",
    job_id: "",
    enabled: false,
    signature_required: true,
  };
}

export function WebhooksPage() {
  const compact = usePhoneLayout();
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle(tr("事件触发"));

  const webhooks = useAsync(
    () => api.get<Webhook[]>("/v1/webhooks", token),
    [token],
  );

  const [draft, setDraft] = useState<Draft | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [enableTarget, setEnableTarget] = useState<Webhook | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<Webhook | null>(null);
  const [deliveries, setDeliveries] = useState<{
    webhook: Webhook;
    rows: WebhookDelivery[];
  } | null>(null);

  const event = !!draft?.event_name?.trim();
  const conversations = useAsync(
    signal => event && !editingId
      ? api.get<{ id: string; title: string }[]>("/v1/conversations", token, { limit: 100 }, signal)
      : Promise.resolve([]),
    [event, editingId, token],
  );

  function startCreate() {
    setEditingId(null);
    setDraft(emptyDraft());
  }

  function startEdit(webhook: Webhook) {
    setEditingId(webhook.id);
    setDraft({
      event_name: webhook.event_name ?? undefined,
      name: webhook.name,
      prompt_template: webhook.prompt_template,
      job_id: webhook.job_id ?? "",
      enabled: webhook.enabled,
      signature_required: webhook.signature_required,
    });
  }

  async function save() {
    if (!draft) return;
    setBusy(true);
    try {
      if (editingId) {
        await api.patch(`/v1/webhooks/${editingId}`, token, {
          name: draft.name.trim(),
          prompt_template: draft.prompt_template,
          job_id: draft.job_id.trim(),
          enabled: draft.enabled,
          signature_required: draft.signature_required,
        });
      } else {
        await api.post("/v1/webhooks", token, {
          name: draft.name.trim(),
          prompt_template: draft.prompt_template,
          job_id: draft.job_id.trim() || undefined,
          event_name: draft.event_name?.trim() || undefined,
          conversation_id: event ? draft.conversation_id : undefined,
          enabled: draft.enabled,
          signature_required: draft.signature_required,
        });
      }
      setDraft(null);
      webhooks.reload();
      toast.push(editingId ? tr("事件任务已更新") : tr("事件任务已创建"));
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function toggle(webhook: Webhook) {
    if (busy) return;
    setBusy(true);
    try {
      await api.patch(`/v1/webhooks/${webhook.id}`, token, {
        enabled: !webhook.enabled,
      });
      setEnableTarget(null);
      webhooks.reload();
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function rotate(webhook: Webhook) {
    try {
      const updated = await api.post<{ secret: string }>(
        `/v1/webhooks/${webhook.id}/rotate-secret`,
        token,
      );
      webhooks.reload();
      toast.push(tr("新地址已生成：/v1/hooks/{0}", updated.secret));
    } catch (error) {
      toast.push(errorMessage(error), "error");
    }
  }

  async function remove(webhook: Webhook) {
    setBusy(true);
    try {
      await api.delete(`/v1/webhooks/${webhook.id}`, token);
      setDeleteTarget(null);
      webhooks.reload();
      toast.push(tr("Webhook 已删除"));
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function openDeliveries(webhook: Webhook) {
    try {
      const payload = await api.get<{ deliveries: WebhookDelivery[] }>(
        `/v1/webhooks/${webhook.id}/deliveries`,
        token,
      );
      setDeliveries({ webhook, rows: payload.deliveries ?? [] });
    } catch (error) {
      toast.push(errorMessage(error), "error");
    }
  }

  async function copyPath(webhook: Webhook) {
    const path = `/v1/hooks/${webhook.secret}`;
    try {
      await navigator.clipboard.writeText(path);
      toast.push(tr("触发地址已复制"));
    } catch {
      toast.push(path);
    }
  }

  const jobs = useAsync(signal => api.get<Job[]>("/v1/jobs",token,undefined,signal),[token]);
  const label = (id:string) => jobs.data?.find(job=>job.id===id)?.name ?? id;
  const rows = webhooks.data ?? [];

  function renderWebhook(webhook: Webhook) {
    const target = webhook.job_id ? tr("触发任务 {0}", label(webhook.job_id)) : tr("触发一轮对话");
    const created = formatDate(webhook.created_at);
    const address = (
      <button
        type="button"
        onClick={() => copyPath(webhook)}
        className="webhook-copy btn btn-ghost h-7 gap-1 px-2 font-mono text-[12px]"
        title={tr("复制触发地址")}
        aria-label={tr("复制触发地址 · {0}", webhook.name)}
      >
        <Copy size={16} strokeWidth={1.5} />
        <span><span className="webhook-prefix">/v1/hooks/</span>{webhook.secret.slice(0, 8)}…</span>
      </button>
    );
    const control = (
      <Toggle
        ariaLabel={(webhook.enabled ? tr("暂停 ") : tr("启用 ")) + webhook.name}
        checked={webhook.enabled}
        onChange={() => webhook.enabled ? void toggle(webhook) : setEnableTarget(webhook)}
      />
    );
    const signature = webhook.signature_required
      ? <Badge tone="purple">{tr("需签名")}</Badge>
      : <Badge tone="neutral">{tr("免签名")}</Badge>;
    const actions = (
      <div className="webhook-actions flex items-center gap-1">
        <Button type="button" variant="ghost" icon={compact ? Pencil : undefined} onClick={() => startEdit(webhook)}>{tr("编辑")}</Button>
        <Button type="button" variant="ghost" icon={ScrollText} onClick={() => openDeliveries(webhook)}>{tr("记录")}</Button>
        <Button type="button" variant="ghost" icon={KeyRound} onClick={() => rotate(webhook)} title={tr("换一个新的密钥地址")}>{tr("轮换")}</Button>
        <Button type="button" variant="ghost" icon={Trash2} className="text-danger" onClick={() => setDeleteTarget(webhook)}>{tr("删除")}</Button>
      </div>
    );

    if (compact) {
      return (
        <li key={webhook.id} className="webhook-item" aria-label={webhook.name}>
          <div className="webhook-title">
            <h2 className="text-section font-semibold text-ink">{webhook.name}</h2>
            {control}
          </div>
          <div className="webhook-meta">
            <span>{target}</span>
            <time dateTime={webhook.created_at}><span className="sr-only">{tr("创建于")}</span>{created}</time>
          </div>
          <div className="webhook-address">{address}{signature}</div>
          {actions}
        </li>
      );
    }

    return (
      <tr key={webhook.id}>
        <td>
          <div className="font-semibold text-ink">{webhook.name}</div>
          <div className="text-[12px] text-ink-faint">{target}</div>
        </td>
        <td>{address}</td>
        <td><div className="flex items-center gap-2">{control}{signature}</div></td>
        <td className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">{created}</td>
        <td>{actions}</td>
      </tr>
    );
  }

  const toolbar = (
    <>
      <Button
        variant={compact ? "ghost" : "utility"}
        icon={RefreshCw}
        onClick={webhooks.reload}
        loading={webhooks.loading}
        aria-label={tr("刷新")}
      >
        {!compact && tr("刷新")}
      </Button>
      <Button variant="primary" icon={Plus} onClick={startCreate} aria-label={tr("新建事件任务")}>
        {compact ? tr("新建") : tr("新建事件任务")}
      </Button>
    </>
  );

  return (
    <div className="animate-fade-up">
      {compact ? (
        <div className="webhook-toolbar">
          <h1 className="text-section font-semibold text-ink">{tr("事件触发")}</h1>
          {toolbar}
        </div>
      ) : (
        <PageHeader title={tr("事件触发")} actions={toolbar} />
      )}

      {webhooks.error ? (
        <ErrorBanner message={webhooks.error} onRetry={webhooks.reload} />
      ) : (
        <Card className="overflow-hidden">
          {webhooks.loading ? (
            <LoadingRows rows={4} columns={4} />
          ) : !rows.length ? (
            <EmptyState
              icon={WebhookIcon}
              title={tr("添加第一个事件任务")}
              description={tr("收到匹配的请求时，让助手按指令处理，或运行已有的定时任务。")}
            />
          ) : compact ? (
            <ul className="divide-y divide-hairline" aria-label={tr("事件任务")}>
              {rows.map(renderWebhook)}
            </ul>
          ) : (
            <div className="webhook-table overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th>{tr("名称")}</th>
                    <th>{tr("触发地址")}</th>
                    <th>{tr("状态")}</th>
                    <th className="hidden lg:table-cell">{tr("创建时间")}</th>
                    <th className="w-px">{tr("操作")}</th>
                  </tr>
                </thead>
                <tbody>{rows.map(renderWebhook)}</tbody>
              </table>
            </div>
          )}
        </Card>
      )}

      <Modal
        open={draft !== null}
        onClose={() => setDraft(null)}
        title={editingId ? tr("编辑事件任务") : tr("新建事件任务")}
        footer={
          <>
            <Button variant="ghost" onClick={() => setDraft(null)}>
              {tr("取消")}
            </Button>
            <Button
              variant="primary"
              onClick={save}
              loading={busy}
              disabled={!draft?.name.trim() || (!draft.job_id && !draft.prompt_template.trim()) || (event && !editingId && !draft.conversation_id)}
            >
              {draft?.enabled ? tr("保存并启用") : editingId ? tr("保存为已暂停") : tr("创建为已暂停")}
            </Button>
          </>
        }
      >
        {draft ? (
          <div className="space-y-3">
            {editingId && webhooks.data?.find(row=>row.id===editingId)?.event_name &&
              <p>{tr("触发事件 · ")}{webhooks.data.find(row=>row.id===editingId)?.event_name}</p>}
            <Field label={tr("名称")}>
              <Input
                value={draft.name}
                onChange={(event) =>
                  setDraft({ ...draft, name: event.target.value })
                }
                placeholder={tr("例如：GitHub 推送")}
                maxLength={100}
              />
            </Field>
            {!draft.job_id && <Field label={tr("提示词模板")}>
              <Textarea
                value={draft.prompt_template}
                onChange={(event) =>
                  setDraft({ ...draft, prompt_template: event.target.value })
                }
                placeholder={tr("收到请求后要说的话，可用 {{payload.field}} 引用请求体")}
                rows={4}
              />
            </Field>}
            {!event && <Field label={tr("执行方式")}>
              <Select value={draft.job_id} onChange={event => setDraft({ ...draft, job_id:event.target.value })}>
                <option value="">{tr("使用提示词模板")}</option>
                {draft.job_id && !jobs.data?.some(job=>job.id===draft.job_id) &&
                  <option value={draft.job_id}>{tr("原任务 · {0}", draft.job_id)}</option>}
                {jobs.data?.map(job=><option key={job.id} value={job.id}>
                  {job.name}{!job.enabled ? tr("（已暂停）") : ""}
                </option>)}
              </Select>
            </Field>}
            {!event && jobs.error && <ErrorBanner message={jobs.error} onRetry={jobs.reload} />}
            {!editingId && !draft.job_id.trim() && draft.signature_required && (
              <Field label={tr("事件名称（可选）")}>
                <Input value={draft.event_name ?? ""} onChange={e => setDraft({ ...draft, event_name: e.target.value })}
                  placeholder={tr("例如 file.updated")} maxLength={100} />
              </Field>
            )}
            {event && !editingId && (
              <Field label={tr("接收对话")} error={conversations.error ?? undefined}>
                <Select value={draft.conversation_id ?? ""} onChange={e => setDraft({ ...draft, conversation_id: e.target.value })}>
                  <option value="">{conversations.loading ? tr("正在读取对话…") : tr("选择接收事件的对话")}</option>
                  {conversations.data?.map(c => <option key={c.id} value={c.id}>{c.title || tr("新对话")}</option>)}
                </Select>
              </Field>
            )}
            <label className="flex items-center gap-2 text-[13px] text-ink-secondary">
              <Toggle
                ariaLabel={tr("启用触发器")}
                checked={draft.enabled}
                onChange={(next) => setDraft({ ...draft, enabled: next })}
              />
              {tr("启用触发器")}
            </label>
            <label className="flex items-center gap-2 text-[13px] text-ink-secondary">
              <Toggle
                ariaLabel={tr("要求 HMAC 签名")}
                disabled={event}
                checked={draft.signature_required}
                onChange={(next) =>
                  setDraft({ ...draft, signature_required: next })
                }
              />
              {tr("要求 HMAC 签名（X-Webhook-Signature）")}
            </label>
          </div>
        ) : null}
      </Modal>

      <Modal
        open={Boolean(deliveries)}
        onClose={() => setDeliveries(null)}
        title={tr("触发记录")}
        width="max-w-3xl"
        footer={
          <>
            <Button
              variant="utility"
              onClick={() => deliveries && openDeliveries(deliveries.webhook)}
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
                    <th>{tr("状态")}</th>
                    <th>{tr("会话")}</th>
                    <th>{tr("时间")}</th>
                  </tr>
                </thead>
                <tbody>
                  {deliveries.rows.map((row) => (
                    <tr key={row.id}>
                      <td>
                        <Badge tone={row.status === "ok" ? "green" : "red"}>
                          {row.status}
                        </Badge>
                        {row.error ? (
                          <div className="mt-1 text-[12px] text-danger">
                            {row.error}
                          </div>
                        ) : null}
                      </td>
                      <td className="font-mono text-[12px] text-ink-muted">
                        {row.conversation_id ?? "—"}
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
            <EmptyState icon={ScrollText} title={tr("触发记录为空")} />
          )
        ) : null}
      </Modal>

      <ConfirmDialog
        open={Boolean(enableTarget)}
        onClose={() => setEnableTarget(null)}
        onConfirm={() => enableTarget && toggle(enableTarget)}
        icon={WebhookIcon}
        title={tr("启用「{0}」？", enableTarget?.name)}
        confirmLabel={tr("启用触发器")}
        loading={busy}
      />
      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={() => deleteTarget && remove(deleteTarget)}
        icon={Trash2}
        title={tr("删除「{0}」？", deleteTarget?.name)}
        message={tr("原触发地址将失效。")}
        confirmLabel={tr("删除")}
        danger
        loading={busy}
      />
    </div>
  );
}
