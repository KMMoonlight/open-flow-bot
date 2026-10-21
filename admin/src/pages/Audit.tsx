import { Fragment, useState } from "react";
import { ChevronDown, ScrollText, Search } from "lucide-react";
import { useAuth } from "@/auth";
import { api, formatDate } from "@/api";
import { useAsync, useDebounced, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Card,
  EmptyState,
  ErrorBanner,
  Input,
  LoadingRows,
  PageHeader,
  cn,
} from "@/components/ui";
import type { AuditResponse } from "@/types";

export function AuditPage() {
  const token = useAuth().token!;
  const [action, setAction] = useState("");
  const debouncedAction = useDebounced(action, 350);
  const [open, setOpen] = useState<Record<number, boolean>>({});
  useDocumentTitle("审计日志");

  const audit = useAsync(
    () =>
      api.get<AuditResponse>("/v1/audit", token, {
        limit: 300,
        action: debouncedAction.trim() || undefined,
      }),
    [token, debouncedAction],
  );

  return (
    <div className="animate-fade-up">
      <PageHeader
        eyebrow="System"
        title="审计日志"
        description="设备、用户、审批与安全相关操作的时间线。action 使用精确匹配。"
      />

      <div className="mb-4 flex flex-wrap items-center gap-2">
        <div className="relative min-w-[240px] flex-1 sm:max-w-sm">
          <Search
            size={15}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={action}
            onChange={(event) => setAction(event.target.value)}
            placeholder="精确过滤 action，例如 device.token_rotated"
            className="pl-9"
          />
        </div>
        <span className="ml-auto text-[12px] text-ink-faint">
          {audit.data?.entries.length ?? 0} 条记录
        </span>
      </div>

      {audit.error ? (
        <ErrorBanner message={audit.error} onRetry={audit.reload} />
      ) : (
        <Card className="overflow-hidden">
          {audit.loading ? (
            <LoadingRows rows={8} columns={4} />
          ) : !audit.data?.entries.length ? (
            <EmptyState
              icon={ScrollText}
              title="没有审计记录"
              description={
                action
                  ? "没有匹配该 action 的事件，检查拼写或清空过滤。"
                  : "设备、用户与安全操作会写入审计日志。"
              }
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th className="w-16">#</th>
                    <th>Action</th>
                    <th className="hidden md:table-cell">Target</th>
                    <th className="hidden lg:table-cell">Device</th>
                    <th>Time</th>
                    <th className="w-10" />
                  </tr>
                </thead>
                <tbody>
                  {audit.data.entries.map((entry) => {
                    const expanded = open[entry.id];
                    return (
                      <Fragment key={entry.id}>
                        <tr>
                          <td className="text-[11px] text-ink-faint">{entry.id}</td>
                          <td>
                            <span className="font-medium text-ink">
                              {entry.action}
                            </span>
                          </td>
                          <td className="hidden max-w-[280px] truncate md:table-cell">
                            {entry.target ?? "—"}
                          </td>
                          <td className="hidden lg:table-cell">
                            {entry.device_id ? (
                              <Badge tone="neutral">
                                {entry.device_id.slice(0, 8)}
                              </Badge>
                            ) : (
                              "—"
                            )}
                          </td>
                          <td className="whitespace-nowrap text-[12px] text-ink-faint">
                            {formatDate(entry.created_at)}
                          </td>
                          <td>
                            {entry.detail ? (
                              <button
                                type="button"
                                onClick={() =>
                                  setOpen({
                                    ...open,
                                    [entry.id]: !expanded,
                                  })
                                }
                                className="btn btn-ghost h-8 w-8 p-0"
                                aria-label="查看详情"
                              >
                                <ChevronDown
                                  size={14}
                                  className={cn(
                                    "transition-transform",
                                    expanded && "rotate-180",
                                  )}
                                />
                              </button>
                            ) : null}
                          </td>
                        </tr>
                        {expanded && entry.detail ? (
                          <tr>
                            <td colSpan={6} className="bg-[#fbfaf9]">
                              <pre className="max-h-64 overflow-auto whitespace-pre-wrap text-[11px] leading-relaxed text-ink-secondary">
                                {JSON.stringify(entry.detail, null, 2)}
                              </pre>
                            </td>
                          </tr>
                        ) : null}
                      </Fragment>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      )}
    </div>
  );
}
