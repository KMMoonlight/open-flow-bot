import { useMemo, useState } from "react";
import {
  Check,
  RefreshCw,
  ShieldCheck,
  ShieldX,
  SkipForward,
} from "lucide-react";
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
  PageHeader,
  Textarea,
  cn,
  useToast,
} from "@/components/ui";
import type { Approval } from "@/types";

type Filter = "pending" | "all";

function decisionTone(approval: Approval) {
  if (approval.status === "pending") return "orange" as const;
  if (approval.status === "allowed") return "green" as const;
  if (approval.status === "denied") return "red" as const;
  return "neutral" as const;
}

export function ApprovalsPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const [filter, setFilter] = useState<Filter>("pending");
  const [answers, setAnswers] = useState<Record<string, string>>({});
  const [busyId, setBusyId] = useState<string | null>(null);
  useDocumentTitle("审批");

  const approvals = useAsync(
    () =>
      api.get<Approval[]>("/v1/approvals", token, {
        status: filter,
        limit: 200,
      }),
    [token, filter],
  );

  const pendingCount = useMemo(
    () =>
      (approvals.data ?? []).filter((approval) => approval.status === "pending")
        .length,
    [approvals.data],
  );

  async function decide(
    approval: Approval,
    decision: "allow_once" | "allow_always" | "deny" | "skip",
    withAnswer = false,
  ) {
    setBusyId(approval.id);
    try {
      const answer = answers[approval.id]?.trim();
      if (withAnswer && !answer) {
        toast.push("请先填写回答", "error");
        return;
      }
      await api.post<Approval>(
        `/v1/approvals/${approval.id}/decision`,
        token,
        {
          decision,
          answer: withAnswer ? answer : undefined,
        },
      );
      toast.push(
        decision === "deny"
          ? "已拒绝"
          : decision === "skip"
            ? "已跳过"
            : "已批准",
      );
      approvals.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusyId(null);
    }
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="审批队列"
        actions={
          <Button
            variant="utility"
            icon={RefreshCw}
            onClick={approvals.reload}
            loading={approvals.loading}
          >
            刷新
          </Button>
        }
      />

      <div className="mb-2 flex items-center gap-2">
        <div className="inline-flex overflow-hidden rounded border border-hairline bg-surface">
          {(
            [
              ["pending", "待处理"],
              ["all", "全部"],
            ] as [Filter, string][]
          ).map(([value, label]) => (
            <button
              key={value}
              type="button"
              onClick={() => setFilter(value)}
              className={cn(
                "px-2.5 py-1 text-[12px] font-medium transition-colors",
                filter === value
                  ? "bg-canvas text-ink"
                  : "text-ink-muted hover:text-ink",
              )}
            >
              {label}
              {value === "pending" && pendingCount ? (
                <span className="ml-1 text-[10px] font-semibold text-[#9a3d00]">
                  {pendingCount}
                </span>
              ) : null}
            </button>
          ))}
        </div>
        <span className="ml-auto text-[11px] text-ink-faint">
          {approvals.data?.length ?? 0} 条
        </span>
      </div>

      {approvals.error ? (
        <ErrorBanner message={approvals.error} onRetry={approvals.reload} />
      ) : approvals.loading ? (
        <Card>
          <LoadingRows rows={4} columns={3} />
        </Card>
      ) : !approvals.data?.length ? (
        <Card>
          <EmptyState
            icon={ShieldCheck}
            title={filter === "pending" ? "审批队列为空" : "还没有审批记录"}
          />
        </Card>
      ) : (
        <Card className="overflow-hidden">
          <div className="divide-y divide-hairline">
            {approvals.data.map((approval) => {
              const isAskUser = approval.tool === "ask_user";
              const isPending = approval.status === "pending";
              return (
                <div key={approval.id} className="px-3.5 py-2.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-[13px] font-semibold text-ink">
                      {approval.tool}
                    </span>
                    <Badge tone={decisionTone(approval)}>{approval.status}</Badge>
                    <span className="text-[10px] text-ink-faint">
                      {formatRelative(approval.created_at)}
                    </span>
                    <span className="code hidden text-[10px] sm:inline">
                      {approval.id}
                    </span>
                    {isPending ? (
                      <div className="ml-auto flex flex-wrap items-center gap-1">
                        {isAskUser ? (
                          <>
                            <Button
                              variant="primary"
                              icon={Check}
                              loading={busyId === approval.id}
                              onClick={() => decide(approval, "allow_once", true)}
                            >
                              提交回答
                            </Button>
                            <Button
                              variant="ghost"
                              icon={SkipForward}
                              disabled={busyId === approval.id}
                              onClick={() => decide(approval, "skip")}
                            >
                              跳过
                            </Button>
                          </>
                        ) : (
                          <>
                            <Button
                              variant="primary"
                              icon={Check}
                              loading={busyId === approval.id}
                              onClick={() => decide(approval, "allow_once")}
                            >
                              允许一次
                            </Button>
                            <Button
                              variant="utility"
                              disabled={busyId === approval.id}
                              onClick={() => decide(approval, "allow_always")}
                            >
                              始终允许
                            </Button>
                            <Button
                              variant="ghost"
                              icon={ShieldX}
                              disabled={busyId === approval.id}
                              onClick={() => decide(approval, "deny")}
                            >
                              拒绝
                            </Button>
                          </>
                        )}
                      </div>
                    ) : null}
                  </div>

                  {approval.reason ? (
                    <p className="mt-0.5 line-clamp-2 text-[12px] text-ink-muted">
                      {approval.reason}
                    </p>
                  ) : null}

                  {approval.expires_at || approval.decided_at ? (
                    <div className="mt-0.5 flex flex-wrap items-center gap-2 text-[10px] text-ink-faint">
                      {approval.expires_at ? (
                        <span>过期 {formatDate(approval.expires_at)}</span>
                      ) : null}
                      {approval.decided_at ? (
                        <span>处理 {formatDate(approval.decided_at)}</span>
                      ) : null}
                    </div>
                  ) : null}

                  {isAskUser && isPending ? (
                    <Textarea
                      value={answers[approval.id] ?? ""}
                      onChange={(event) =>
                        setAnswers({
                          ...answers,
                          [approval.id]: event.target.value,
                        })
                      }
                      placeholder="输入澄清回答…"
                      className="mt-1.5 min-h-14"
                    />
                  ) : null}

                  {approval.action !== null && approval.action !== undefined ? (
                    <details className="mt-1">
                      <summary className="cursor-pointer text-[11px] text-ink-faint hover:text-ink-muted">
                        调用参数
                      </summary>
                      <pre className="mt-1 max-h-64 overflow-auto rounded border border-hairline bg-[#fbfaf9] p-2 text-[10px] leading-relaxed text-ink-secondary">
                        {JSON.stringify(approval.action, null, 2)}
                      </pre>
                    </details>
                  ) : null}
                </div>
              );
            })}
          </div>
        </Card>
      )}
    </div>
  );
}
