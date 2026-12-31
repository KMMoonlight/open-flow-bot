import { Fragment, useMemo, useState } from "react";
import { ChevronDown, ScrollText, Search } from "lucide-react";
import { useAuth } from "@/auth";
import { auditActions, auditSummary } from "@/auditSummary";
import { api, formatDate } from "@/api";
import { useAsync, useDebounced, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  EmptyState,
  ErrorBanner,
  Input,
  LoadingRows,
  PageHeader,
  cn,
} from "@/components/ui";
import type { AuditResponse, UsersResponse } from "@/types";

export function AuditPage() {
  const { token, me } = useAuth();
  const [action, setAction] = useState("");
  const debouncedAction = useDebounced(action, 350);
  const [open, setOpen] = useState<Record<number, boolean>>({});
  useDocumentTitle("审计日志");

  const audit = useAsync(
    () =>
      api.get<AuditResponse>("/v1/audit", token!, {
        limit: 300,
        action: debouncedAction.trim() || undefined,
      }),
    [token, debouncedAction],
  );

  const users = useAsync(
    async () => {
      try {
        return await api.get<UsersResponse>("/v1/users", token!);
      } catch {
        return null;
      }
    },
    [token],
  );

  const userNames = useMemo(() => {
    const map = new Map<string, string>();
    for (const user of users.data?.users ?? []) {
      map.set(user.id, user.name);
    }
    return map;
  }, [users.data]);

  return (
    <div className="animate-fade-up">
      <PageHeader title="审计日志" actions={<span className="text-[13px] text-ink-muted [overflow-wrap:anywhere]">当前账号 · {me?.user.name}</span>} />

      <div className="mb-2 flex flex-wrap items-center gap-2">
        <div className="relative min-w-[240px] flex-1 sm:max-w-sm">
          <Search
            size={16} strokeWidth={1.5}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={action}
            onChange={(event) => setAction(event.target.value)}
            aria-label="精确筛选操作标识"
            placeholder="操作标识，例如 user.updated"
            list="audit-actions"
            className="pl-9"
          />
          <datalist id="audit-actions">
            {Array.from(auditActions, ([value, label]) => <option key={value} value={value} label={label} />)}
          </datalist>
        </div>
        {action && <Button variant="utility" size="sm" onClick={() => setAction("")}>清除筛选</Button>}
        <span className="ml-auto text-[12px] text-ink-faint">
          {audit.loading ? "正在读取…" : audit.data ? `最近 ${audit.data.entries.length} 条记录` : ""}
        </span>
      </div>

      {audit.error ? (
        <ErrorBanner message={audit.error} onRetry={audit.reload} />
      ) : (
        <Card className="overflow-hidden">
          {audit.loading ? (
            <LoadingRows rows={8} columns={4} />
          ) : !audit.data?.entries.length ? (
            <EmptyState icon={ScrollText} title={debouncedAction.trim() ? "没有匹配的操作" : "当前账号暂无审计记录"} />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th>操作</th>
                    <th>对象</th>
                    <th>设备</th>
                    <th>时间</th>
                    <th className="w-12 text-right">详情</th>
                  </tr>
                </thead>
                <tbody>
                  {audit.data.entries.map((entry) => {
                    const expanded = !!open[entry.id];
                    const summary = auditSummary(entry);
                    const targetName = entry.target ? userNames.get(entry.target) : undefined;
                    const targetDisplay = targetName
                      ? targetName
                      : entry.target && /^[0-9a-f]{32}$/i.test(entry.target)
                        ? entry.target.slice(0, 8)
                        : entry.target ?? "—";
                    return (
                      <Fragment key={entry.id}>
                        <tr>
                          <td>
                            <span className="font-medium text-ink">{summary}</span>
                            {summary !== entry.action && <code className="block text-[12px] text-ink-muted">{entry.action}</code>}
                          </td>
                          <td className={cn("max-w-[280px] truncate", !targetName && entry.target && "font-mono text-[12px]")} title={entry.target ?? undefined}>
                            {targetDisplay}
                          </td>
                          <td>
                            {entry.device_id ? (
                              <Badge tone="neutral">
                                {entry.device_id.slice(0, 8)}
                              </Badge>
                            ) : (
                              "—"
                            )}
                          </td>
                          <td className="whitespace-nowrap text-[12px] text-ink-faint tabular-nums">
                            {formatDate(entry.created_at)}
                          </td>
                          <td className="text-right">
                            <button
                              type="button"
                              onClick={() => setOpen(current => ({ ...current, [entry.id]: !expanded }))}
                              className="btn btn-ghost h-8 w-8 p-0"
                              aria-label={`第 ${entry.id} 条记录详情`}
                              aria-expanded={expanded}
                              aria-controls={expanded ? `audit-${entry.id}` : undefined}
                            >
                              <ChevronDown size={16} strokeWidth={1.5} className={cn("transition-transform", expanded && "rotate-180")} />
                            </button>
                          </td>
                        </tr>
                        {expanded && (
                          <tr id={`audit-${entry.id}`}>
                            <td colSpan={5} className="bg-canvas">
                              <dl className="space-y-1 text-[12px] text-ink-secondary">
                                <div><dt className="inline">序号 · </dt><dd className="inline tabular-nums">{entry.id}</dd></div>
                                <div><dt className="inline">对象 · </dt><dd className="inline font-mono">{entry.target ?? "—"}</dd></div>
                                <div><dt className="inline">设备 · </dt><dd className="inline font-mono">{entry.device_id ?? "—"}</dd></div>
                              </dl>
                              {entry.detail != null && <pre className="mt-2 max-h-64 overflow-auto whitespace-pre-wrap text-[12px] leading-relaxed text-ink-secondary">
                                {JSON.stringify(entry.detail, null, 2)}
                              </pre>}
                            </td>
                          </tr>
                        )}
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
