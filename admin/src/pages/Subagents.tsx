import { useState } from "react";
import { Ban, Bot, RefreshCw, ScrollText } from "lucide-react";
import { useAuth } from "@/auth";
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
  PageHeader,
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

export function SubagentsPage() {
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle("子代理");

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

  const rows = runs.data ?? [];

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="子代理"
        actions={
          <Button
            variant="utility"
            icon={RefreshCw}
            onClick={runs.reload}
            loading={runs.loading}
          >
            刷新
          </Button>
        }
      />

      {runs.error ? (
        <ErrorBanner message={runs.error} onRetry={runs.reload} />
      ) : (
        <Card className="overflow-hidden">
          {runs.loading ? (
            <LoadingRows rows={4} columns={5} />
          ) : !rows.length ? (
            <EmptyState
              icon={Bot}
              title="还没有子代理运行"
              description="主助手在需要并行处理时会把任务分给子代理，每次运行都会记在这里。"
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell">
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
                      <td>
                        <div className="max-w-[380px] truncate font-medium text-ink">
                          {run.goal}
                        </div>
                        <div className="font-mono text-[11px] text-ink-faint">
                          {run.child_conversation_id}
                        </div>
                      </td>
                      <td>
                        <Badge tone={statusTone(run.status)}>{run.status}</Badge>
                        {run.error ? (
                          <div className="mt-0.5 max-w-[260px] truncate text-[11px] text-[#b42318]">
                            {run.error}
                          </div>
                        ) : null}
                      </td>
                      <td className="hidden text-[12px] text-ink-muted md:table-cell">
                        {run.depth}
                      </td>
                      <td className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatRelative(run.created_at)}
                      </td>
                      <td>
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => setDetail(run)}
                            className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px]"
                          >
                            <ScrollText size={13} />
                            详情
                          </button>
                          {run.status === "running" ? (
                            <button
                              type="button"
                              onClick={() => cancel(run)}
                              className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px] text-[#b42318]"
                            >
                              <Ban size={13} />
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
        title="子代理运行详情"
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
                <div className="label mb-0.5">状态</div>
                <Badge tone={statusTone(detail.status)}>{detail.status}</Badge>
              </div>
              <div>
                <div className="label mb-0.5">层级</div>
                <div className="text-ink">{detail.depth}</div>
              </div>
              <div>
                <div className="label mb-0.5">父会话</div>
                <div className="font-mono text-[12px] text-ink-muted">
                  {detail.parent_conversation_id}
                </div>
              </div>
              <div>
                <div className="label mb-0.5">子会话</div>
                <div className="font-mono text-[12px] text-ink-muted">
                  {detail.child_conversation_id}
                </div>
              </div>
              <div>
                <div className="label mb-0.5">开始</div>
                <div className="text-ink-muted">{formatDate(detail.created_at)}</div>
              </div>
              <div>
                <div className="label mb-0.5">结束</div>
                <div className="text-ink-muted">
                  {detail.finished_at ? formatDate(detail.finished_at) : "—"}
                </div>
              </div>
            </div>
            <div>
              <div className="label mb-0.5">任务</div>
              <div className="whitespace-pre-wrap text-ink">{detail.goal}</div>
            </div>
            {detail.result ? (
              <div>
                <div className="label mb-0.5">结果</div>
                <pre className="max-h-[40vh] overflow-auto whitespace-pre-wrap rounded-lg bg-canvas p-2 font-mono text-[12px] text-ink-muted">
                  {detail.result_json
                    ? JSON.stringify(detail.result_json, null, 2)
                    : detail.result}
                </pre>
              </div>
            ) : null}
            {detail.error ? (
              <div>
                <div className="label mb-0.5">错误</div>
                <div className="text-[#b42318]">{detail.error}</div>
              </div>
            ) : null}
          </div>
        ) : null}
      </Modal>
    </div>
  );
}
