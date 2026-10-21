import { useMemo, useState } from "react";
import {
  Check,
  ChevronDown,
  Clock,
  ShieldCheck,
  ShieldX,
  SkipForward,
  Terminal,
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
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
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
        eyebrow="Automation"
        title="审批队列"
        description="危险命令、浏览器交互和需要澄清的请求会停在这里。无人值守任务遇到审批会直接 fail-closed。"
        actions={
          <Button
            variant="utility"
            icon={Clock}
            onClick={approvals.reload}
            loading={approvals.loading}
          >
            刷新
          </Button>
        }
      />

      <div className="mb-4 flex items-center gap-2">
        <div className="inline-flex rounded-lg border border-hairline bg-surface p-1">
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
                "rounded-md px-3 py-1.5 text-[13px] font-medium transition-colors",
                filter === value
                  ? "bg-canvas text-ink shadow-sm"
                  : "text-ink-muted hover:text-ink",
              )}
            >
              {label}
              {value === "pending" && pendingCount ? (
                <span className="ml-1.5 rounded-full bg-[#fff1e5] px-1.5 py-0.5 text-[10px] font-semibold text-[#9a3d00]">
                  {pendingCount}
                </span>
              ) : null}
            </button>
          ))}
        </div>
        <span className="ml-auto text-[12px] text-ink-faint">
          {approvals.data?.length ?? 0} 条记录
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
            description="当工具调用需要人工确认或用户澄清时，会出现在这里。"
          />
        </Card>
      ) : (
        <div className="space-y-3">
          {approvals.data.map((approval) => {
            const isAskUser = approval.tool === "ask_user";
            const isPending = approval.status === "pending";
            const open = expanded[approval.id];
            return (
              <Card key={approval.id} className="overflow-hidden">
                <div className="flex flex-wrap items-start gap-3 p-4">
                  <span
                    className={cn(
                      "flex h-9 w-9 shrink-0 items-center justify-center rounded-lg",
                      isAskUser
                        ? "bg-[#eaf4fd] text-primary"
                        : "bg-[#fff1e5] text-[#9a3d00]",
                    )}
                  >
                    {isAskUser ? (
                      <Terminal size={16} />
                    ) : (
                      <ShieldX size={16} />
                    )}
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-[14px] font-semibold text-ink">
                        {approval.tool}
                      </span>
                      <Badge tone={decisionTone(approval)}>{approval.status}</Badge>
                      <span className="text-[11px] text-ink-faint">
                        {formatRelative(approval.created_at)}
                      </span>
                    </div>
                    {approval.reason ? (
                      <p className="mt-1 text-[13px] leading-relaxed text-ink-muted">
                        {approval.reason}
                      </p>
                    ) : null}
                    <div className="mt-1 flex flex-wrap items-center gap-2 text-[11px] text-ink-faint">
                      <span className="code">{approval.id}</span>
                      {approval.expires_at ? (
                        <span>过期于 {formatDate(approval.expires_at)}</span>
                      ) : null}
                      {approval.decided_at ? (
                        <span>处理于 {formatDate(approval.decided_at)}</span>
                      ) : null}
                    </div>
                  </div>
                  {isPending ? (
                    <div className="flex flex-wrap items-center gap-1.5">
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

                {isAskUser && isPending ? (
                  <div className="border-t border-hairline bg-[#fbfdff] px-4 py-3">
                    <Textarea
                      value={answers[approval.id] ?? ""}
                      onChange={(event) =>
                        setAnswers({
                          ...answers,
                          [approval.id]: event.target.value,
                        })
                      }
                      placeholder="输入澄清回答…"
                      className="min-h-20 bg-surface"
                    />
                  </div>
                ) : null}

                {approval.action !== null && approval.action !== undefined ? (
                  <div className="border-t border-hairline">
                    <button
                      type="button"
                      onClick={() =>
                        setExpanded({
                          ...expanded,
                          [approval.id]: !open,
                        })
                      }
                      className="flex w-full items-center gap-1.5 px-4 py-2.5 text-left text-[12px] font-medium text-ink-muted hover:bg-canvas/60"
                    >
                      <ChevronDown
                        size={13}
                        className={cn("transition-transform", open && "rotate-180")}
                      />
                      查看调用参数
                    </button>
                    {open ? (
                      <pre className="max-h-80 overflow-auto border-t border-hairline bg-[#fbfaf9] px-4 py-3 text-[11px] leading-relaxed text-ink-secondary">
                        {JSON.stringify(approval.action, null, 2)}
                      </pre>
                    ) : null}
                  </div>
                ) : null}
              </Card>
            );
          })}
        </div>
      )}
    </div>
  );
}
