import { useState } from "react";
import { HubTabs } from "@/workspace/HubTabs";
import {
  Copy,
  KeyRound,
  Plus,
  RefreshCw,
  ScrollText,
  Trash2,
  Webhook as WebhookIcon,
} from "lucide-react";
import { useAuth } from "@/auth";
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
  Textarea,
  Toggle,
  useToast,
} from "@/components/ui";
import type { Webhook, WebhookDelivery } from "@/types";

interface Draft {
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
    enabled: true,
    signature_required: true,
  };
}

export function WebhooksPage() {
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle("Webhook 触发");

  const webhooks = useAsync(
    () => api.get<Webhook[]>("/v1/webhooks", token),
    [token],
  );

  const [draft, setDraft] = useState<Draft | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<Webhook | null>(null);
  const [deliveries, setDeliveries] = useState<{
    webhook: Webhook;
    rows: WebhookDelivery[];
  } | null>(null);

  function startCreate() {
    setEditingId(null);
    setDraft(emptyDraft());
  }

  function startEdit(webhook: Webhook) {
    setEditingId(webhook.id);
    setDraft({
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
          enabled: draft.enabled,
          signature_required: draft.signature_required,
        });
      }
      setDraft(null);
      webhooks.reload();
      toast.push(editingId ? "Webhook 已更新" : "Webhook 已创建");
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function toggle(webhook: Webhook) {
    try {
      await api.patch(`/v1/webhooks/${webhook.id}`, token, {
        enabled: !webhook.enabled,
      });
      webhooks.reload();
    } catch (error) {
      toast.push(errorMessage(error), "error");
    }
  }

  async function rotate(webhook: Webhook) {
    try {
      const updated = await api.post<{ secret: string }>(
        `/v1/webhooks/${webhook.id}/rotate-secret`,
        token,
      );
      webhooks.reload();
      toast.push(`新地址已生成：/v1/hooks/${updated.secret}`);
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
      toast.push("Webhook 已删除");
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
      toast.push("触发地址已复制");
    } catch {
      toast.push(path);
    }
  }

  const rows = webhooks.data ?? [];

  return (
    <div className="animate-fade-up">
      <HubTabs group="automation" />
      <PageHeader
        title="Webhook 触发"
        actions={
          <>
            <Button
              variant="utility"
              icon={RefreshCw}
              onClick={webhooks.reload}
              loading={webhooks.loading}
            >
              刷新
            </Button>
            <Button variant="primary" icon={Plus} onClick={startCreate}>
              新建 Webhook
            </Button>
          </>
        }
      />

      {webhooks.error ? (
        <ErrorBanner message={webhooks.error} onRetry={webhooks.reload} />
      ) : (
        <Card className="overflow-hidden">
          {webhooks.loading ? (
            <LoadingRows rows={4} columns={4} />
          ) : !rows.length ? (
            <EmptyState
              icon={WebhookIcon}
              title="添加第一个 Webhook"
              description="给对方一个带密钥的地址，任何外网系统都能通过它唤醒助手或触发定时任务。"
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell mobile-cards">
                <thead>
                  <tr>
                    <th>名称</th>
                    <th>触发地址</th>
                    <th>状态</th>
                    <th className="hidden lg:table-cell">创建时间</th>
                    <th className="w-[280px]">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((webhook) => (
                    <tr key={webhook.id}>
                      <td data-label="名称">
                        <div className="font-semibold text-ink">{webhook.name}</div>
                        <div className="text-[12px] text-ink-faint">
                          {webhook.job_id
                            ? `触发任务 ${webhook.job_id}`
                            : "触发一轮对话"}
                        </div>
                      </td>
                      <td data-label="触发地址">
                        <button
                          type="button"
                          onClick={() => copyPath(webhook)}
                          className="btn btn-ghost h-7 gap-1 px-2 font-mono text-[12px]"
                          title="复制触发地址"
                        >
                          <Copy size={16} strokeWidth={1.5} />
                          /v1/hooks/{webhook.secret.slice(0, 8)}…
                        </button>
                      </td>
                      <td data-label="状态">
                        <div className="flex items-center gap-2">
                          <Toggle
                            checked={webhook.enabled}
                            onChange={() => toggle(webhook)}
                          />
                          {webhook.signature_required ? (
                            <Badge tone="purple">需签名</Badge>
                          ) : (
                            <Badge tone="neutral">免签名</Badge>
                          )}
                        </div>
                      </td>
                      <td data-label="创建时间" className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatDate(webhook.created_at)}
                      </td>
                      <td data-label="操作">
                        <div className="flex flex-wrap items-center gap-1">
                          <button
                            type="button"
                            onClick={() => startEdit(webhook)}
                            className="btn btn-ghost h-8 px-2 text-[13px]"
                          >
                            编辑
                          </button>
                          <button
                            type="button"
                            onClick={() => openDeliveries(webhook)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                          >
                            <ScrollText size={16} strokeWidth={1.5} />
                            记录
                          </button>
                          <button
                            type="button"
                            onClick={() => rotate(webhook)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                            title="换一个新的密钥地址"
                          >
                            <KeyRound size={16} strokeWidth={1.5} />
                            轮换
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(webhook)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px] text-danger"
                          >
                            <Trash2 size={16} strokeWidth={1.5} />
                            删除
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
        title={editingId ? "编辑 Webhook" : "新建 Webhook"}
        footer={
          <>
            <Button variant="ghost" onClick={() => setDraft(null)}>
              取消
            </Button>
            <Button
              variant="primary"
              onClick={save}
              loading={busy}
              disabled={!draft?.name.trim()}
            >
              保存
            </Button>
          </>
        }
      >
        {draft ? (
          <div className="space-y-3">
            <Field label="名称">
              <Input
                value={draft.name}
                onChange={(event) =>
                  setDraft({ ...draft, name: event.target.value })
                }
                placeholder="例如：GitHub 推送"
                maxLength={100}
              />
            </Field>
            <Field label="提示词模板（可选）">
              <Textarea
                value={draft.prompt_template}
                onChange={(event) =>
                  setDraft({ ...draft, prompt_template: event.target.value })
                }
                placeholder="收到请求后要说的话，可用 {{payload.field}} 引用请求体"
                rows={4}
              />
            </Field>
            <Field label="触发定时任务 ID（可选）">
              <Input
                value={draft.job_id}
                onChange={(event) =>
                  setDraft({ ...draft, job_id: event.target.value })
                }
                placeholder="选择后直接触发该任务"
              />
            </Field>
            <label className="flex items-center gap-2 text-[13px] text-ink-secondary">
              <Toggle
                checked={draft.enabled}
                onChange={(next) => setDraft({ ...draft, enabled: next })}
              />
              启用
            </label>
            <label className="flex items-center gap-2 text-[13px] text-ink-secondary">
              <Toggle
                checked={draft.signature_required}
                onChange={(next) =>
                  setDraft({ ...draft, signature_required: next })
                }
              />
              要求 HMAC 签名（X-Wency-Signature）
            </label>
          </div>
        ) : null}
      </Modal>

      <Modal
        open={Boolean(deliveries)}
        onClose={() => setDeliveries(null)}
        title={deliveries ? `触发记录 · ${deliveries.webhook.name}` : "触发记录"}
        width="max-w-3xl"
        footer={
          <>
            <Button
              variant="utility"
              onClick={() => deliveries && openDeliveries(deliveries.webhook)}
            >
              刷新
            </Button>
            <Button variant="primary" onClick={() => setDeliveries(null)}>
              关闭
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
                    <th>状态</th>
                    <th>会话</th>
                    <th>时间</th>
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
            <EmptyState icon={ScrollText} title="触发记录为空" />
          )
        ) : null}
      </Modal>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={() => deleteTarget && remove(deleteTarget)}
        title="删除 Webhook？"
        message={
          <>
            Webhook{" "}
            <strong className="font-semibold text-ink">
              {deleteTarget?.name}
            </strong>{" "}
            及原触发地址将一起移除。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}
