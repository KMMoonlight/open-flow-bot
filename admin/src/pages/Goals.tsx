import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { HubTabs } from "@/workspace/HubTabs";
import { Plus, RefreshCw, Target, Trash2 } from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatRelative } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  Field,
  LoadingRows,
  Modal,
  PageHeader,
  Select,
  Textarea,
  useToast,
} from "@/components/ui";
import type { Goal } from "@/types";

interface ConversationOption {
  id: string;
  title: string;
  bot_id: string;
}

const STATUSES = ["active", "paused", "completed", "cancelled"] as const;

function statusTone(status: string) {
  switch (status) {
    case "active":
      return "green" as const;
    case "paused":
      return "orange" as const;
    case "completed":
      return "blue" as const;
    default:
      return "neutral" as const;
  }
}

const STATUS_LABEL: Record<string, string> = {
  active: "进行中",
  paused: "已暂停",
  completed: "已完成",
  cancelled: "已取消",
};

export function GoalsPage() {
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle("目标");

  const [status, setStatus] = useState("");
  const goals = useAsync(
    () =>
      api.get<Goal[]>(
        `/v1/goals${status ? `?status=${encodeURIComponent(status)}` : ""}`,
        token,
      ),
    [token, status],
  );
  const conversations = useAsync(
    () => api.get<ConversationOption[]>("/v1/conversations?limit=50", token),
    [token],
  );

  const [creating, setCreating] = useState(false);
  const [conversationId, setConversationId] = useState("");
  const [objective, setObjective] = useState("");
  const [deleteTarget, setDeleteTarget] = useState<Goal | null>(null);
  const [busy, setBusy] = useState(false);

  async function create() {
    setBusy(true);
    try {
      await api.post("/v1/goals", token, {
        conversation_id: conversationId,
        objective: objective.trim(),
      });
      setCreating(false);
      setObjective("");
      setConversationId("");
      goals.reload();
      toast.push("目标已创建");
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function setGoalStatus(goal: Goal, next: string) {
    try {
      await api.patch(`/v1/goals/${goal.id}`, token, { status: next });
      goals.reload();
    } catch (error) {
      toast.push(errorMessage(error), "error");
    }
  }

  async function remove(goal: Goal) {
    setBusy(true);
    try {
      await api.delete(`/v1/goals/${goal.id}`, token);
      setDeleteTarget(null);
      goals.reload();
      toast.push("目标已删除");
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  const rows = goals.data ?? [];
  const conversationTitles = useMemo(() => {
    const map = new Map<string, string>();
    for (const option of conversations.data ?? []) {
      if (option.title) map.set(option.id, option.title);
    }
    return map;
  }, [conversations.data]);

  return (
    <div className="animate-fade-up">
      <HubTabs group="automation" />
      <PageHeader
        title="目标"
        actions={
          <>
            <Button
              variant="utility"
              icon={RefreshCw}
              onClick={goals.reload}
              loading={goals.loading}
            >
              刷新
            </Button>
            <Button
              variant="primary"
              icon={Plus}
              onClick={() => setCreating(true)}
            >
              新建目标
            </Button>
          </>
        }
      />

      <div className="mb-3 max-w-[200px]">
        <Select value={status} onChange={(event) => setStatus(event.target.value)}>
          <option value="">全部状态</option>
          {STATUSES.map((item) => (
            <option key={item} value={item}>
              {STATUS_LABEL[item]}
            </option>
          ))}
        </Select>
      </div>

      {goals.error ? (
        <ErrorBanner message={goals.error} onRetry={goals.reload} />
      ) : (
        <Card className="overflow-hidden">
          {goals.loading ? (
            <LoadingRows rows={4} columns={4} />
          ) : !rows.length ? (
            <EmptyState
              icon={Target}
              title="创建第一个目标"
              description="目标让助手在多轮对话中持续朝一个方向推进，跨轮次保留进度。"
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell mobile-cards">
                <thead>
                  <tr>
                    <th>目标</th>
                    <th>状态</th>
                    <th className="hidden lg:table-cell">更新时间</th>
                    <th className="w-[240px]">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((goal) => {
                    const chatTitle = conversationTitles.get(goal.conversation_id);
                    return (
                    <tr key={goal.id}>
                      <td data-label="目标">
                        <div className="max-w-[420px] truncate font-medium text-ink">
                          {goal.objective}
                        </div>
                        <Link
                          to={`/conversations/${goal.conversation_id}`}
                          className="app-link text-[12px]"
                        >
                          {chatTitle || "查看所属对话"}
                        </Link>
                      </td>
                      <td data-label="状态">
                        <Badge tone={statusTone(goal.status)}>
                          {STATUS_LABEL[goal.status] ?? goal.status}
                        </Badge>
                      </td>
                      <td data-label="更新时间" className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatRelative(goal.updated_at)}
                      </td>
                      <td data-label="操作">
                        <div className="flex flex-wrap items-center gap-1">
                          {goal.status !== "active" ? (
                            <button
                              type="button"
                              onClick={() => setGoalStatus(goal, "active")}
                              className="btn btn-ghost h-8 px-2 text-[13px]"
                            >
                              恢复
                            </button>
                          ) : (
                            <button
                              type="button"
                              onClick={() => setGoalStatus(goal, "paused")}
                              className="btn btn-ghost h-8 px-2 text-[13px]"
                            >
                              暂停
                            </button>
                          )}
                          {goal.status !== "completed" ? (
                            <button
                              type="button"
                              onClick={() => setGoalStatus(goal, "completed")}
                              className="btn btn-ghost h-8 px-2 text-[13px]"
                            >
                              完成
                            </button>
                          ) : null}
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(goal)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px] text-danger"
                          >
                            <Trash2 size={16} strokeWidth={1.5} />
                            删除
                          </button>
                        </div>
                      </td>
                    </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      )}

      <Modal
        open={creating}
        onClose={() => setCreating(false)}
        title="新建目标"
        footer={
          <>
            <Button variant="ghost" onClick={() => setCreating(false)}>
              取消
            </Button>
            <Button
              variant="primary"
              onClick={create}
              loading={busy}
              disabled={!conversationId || !objective.trim()}
            >
              创建
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <Field label="所属会话">
            <Select
              value={conversationId}
              onChange={(event) => setConversationId(event.target.value)}
            >
              <option value="">选择一个会话</option>
              {(conversations.data ?? []).map((option) => (
                <option key={option.id} value={option.id}>
                  {option.title || option.id}
                </option>
              ))}
            </Select>
          </Field>
          <Field label="目标描述">
            <Textarea
              value={objective}
              onChange={(event) => setObjective(event.target.value)}
              placeholder="用一句话写清要达到的结果"
              rows={3}
            />
          </Field>
          <p className="text-[12px] text-ink-faint">
            目标会随会话一起进入上下文，助手每次回复后更新进度。
          </p>
        </div>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={() => deleteTarget && remove(deleteTarget)}
        title="删除目标？"
        message={
          <>
            <strong className="font-semibold text-ink">
              {deleteTarget?.objective}
            </strong>{" "}
            的记录将被删除，进度跟踪同时结束。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}
