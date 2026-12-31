import { useProgressRefresh } from "@/workspace/useProgressRefresh";
import { useState } from "react";
import { Link } from "react-router-dom";
import { Ban, Bot, RefreshCw, ScrollText } from "lucide-react";
import { useAuth } from "@/auth";
import { useDevMode } from "@/devMode";
import { api, errorMessage, formatDate, formatRelative } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  EmptyState,
  ErrorBanner,
  LoadingRows,
  Modal,
  useToast,
} from "@/components/ui";
import type { SubagentRun } from "@/types";

function statusTone(status: string) {
  switch (status) {
    case "ok":
    case "completed":
    case "done":
      return "green" as const;
    case "running":
      return "blue" as const;
    case "failed":
    case "error":
      return "red" as const;
    case "cancelled":
      return "orange" as const;
    default:
      return "neutral" as const;
  }
}

const STATUS_LABELS: Record<string, string> = {
  ok: "已完成",
  completed: "已完成",
  done: "已完成",
  running: "运行中",
  queued: "排队中",
  failed: "执行失败",
  error: "执行失败",
  cancelled: "已取消",
};

export function SubagentsPage() {
  const { token: authToken } = useAuth();
  const { devMode } = useDevMode();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle("执行记录 · 子任务");

  const runs = useAsync(
    () => api.get<SubagentRun[]>("/v1/subagents", token),
    [token],
  );
  const [detail, setDetail] = useState<SubagentRun | null>(null);

  async function cancel(run: SubagentRun) {
    try {
      await api.post(`/v1/subagents/${run.id}/cancel`, token, {});
      runs.reload();
      toast.push("已请求取消");
    } catch (error) {
      toast.push(errorMessage(error), "error");
    }
  }

  useProgressRefresh(runs.reload, runs.loading, 4000);
  const rows = runs.data ?? [];

  return (
    <div className="animate-fade-up">
      <div className="mb-3 flex justify-end">
          <Button
            variant="utility"
            icon={RefreshCw}
            onClick={runs.reload}
            loading={runs.loading}
          >
            刷新
          </Button>
      </div>
      {runs.error ? (
        <ErrorBanner message={runs.error} onRetry={runs.reload} />
      ) : (
        <Card className="overflow-hidden">
          {runs.loading ? (
            <LoadingRows rows={4} columns={5} />
          ) : !rows.length ? (
            <EmptyState
              icon={Bot}
              title="暂无后台协作记录"
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell mobile-cards">
                <thead>
                  <tr>
                    <th>任务</th>
                    <th>状态</th>
                    <th className="hidden md:table-cell">层级</th>
                    <th className="hidden lg:table-cell">开始时间</th>
                    <th className="w-[180px]">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((run) => (
                    <tr key={run.id}>
                      <td data-label="任务">
                        <div className="max-w-[380px] truncate font-medium text-ink">
                          {run.goal}
                        </div>
                        <Link
                          to={`/conversations/${run.child_conversation_id}`}
                          className="app-link text-[12px]"
                        >
                          {devMode ? run.child_conversation_id : "查看协作对话"}
                        </Link>
                      </td>
                      <td data-label="状态">
                        <Badge tone={statusTone(run.status)}>{STATUS_LABELS[run.status] ?? run.status}</Badge>
                        {run.error ? (
                          <div className="mt-1 max-w-[260px] truncate text-[12px] text-danger">
                            {run.error}
                          </div>
                        ) : null}
                      </td>
                      <td data-label="层级" className="hidden text-[12px] text-ink-muted md:table-cell">
                        {run.depth}
                      </td>
                      <td data-label="开始时间" className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatRelative(run.created_at)}
                      </td>
                      <td data-label="操作">
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => setDetail(run)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                          >
                            <ScrollText size={16} strokeWidth={1.5} />
                            详情
                          </button>
                          {run.status === "running" ? (
                            <button
                              type="button"
                              onClick={() => cancel(run)}
                              className="btn btn-ghost h-8 gap-2 px-2 text-[13px] text-danger"
                            >
                              <Ban size={16} strokeWidth={1.5} />
                              取消
                            </button>
                          ) : null}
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
        open={Boolean(detail)}
        onClose={() => setDetail(null)}
        title="后台协作详情"
        width="max-w-3xl"
        footer={
          <Button variant="primary" onClick={() => setDetail(null)}>
            关闭
          </Button>
        }
      >
        {detail ? (
          <div className="space-y-3 text-[13px]">
            <div className="grid gap-2 sm:grid-cols-2">
              <div>
                <div className="label mb-1">状态</div>
                <Badge tone={statusTone(detail.status)}>{STATUS_LABELS[detail.status] ?? detail.status}</Badge>
              </div>
              <div>
                <div className="label mb-1">层级</div>
                <div className="text-ink">{detail.depth}</div>
              </div>
              <div>
                <div className="label mb-1">父会话</div>
                <div className="font-mono text-[12px] text-ink-muted">
                  {detail.parent_conversation_id}
                </div>
              </div>
              <div>
                <div className="label mb-1">子会话</div>
                <div className="font-mono text-[12px] text-ink-muted">
                  {detail.child_conversation_id}
                </div>
              </div>
              <div>
                <div className="label mb-1">开始</div>
                <div className="text-ink-muted">{formatDate(detail.created_at)}</div>
              </div>
              <div>
                <div className="label mb-1">结束</div>
                <div className="text-ink-muted">
                  {detail.finished_at ? formatDate(detail.finished_at) : "—"}
                </div>
              </div>
            </div>
            <div>
              <div className="label mb-1">任务</div>
              <div className="whitespace-pre-wrap text-ink">{detail.goal}</div>
            </div>
            {detail.result ? (
              <div>
                <div className="label mb-1">结果</div>
                <pre className="max-h-[40vh] overflow-auto whitespace-pre-wrap rounded-lg bg-canvas p-2 font-mono text-[12px] text-ink-muted">
                  {detail.result_json
                    ? JSON.stringify(detail.result_json, null, 2)
                    : detail.result}
                </pre>
              </div>
            ) : null}
            {detail.error ? (
              <div>
                <div className="label mb-1">错误</div>
                <div className="text-danger">{detail.error}</div>
              </div>
            ) : null}
          </div>
        ) : null}
      </Modal>
    </div>
  );
}
