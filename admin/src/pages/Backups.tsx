import { useState } from "react";
import {
  DatabaseBackup,
  RefreshCw,
  ShieldCheck,
  Terminal,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatBytes, formatDate } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  LoadingRows,
  PageHeader,
  useToast,
} from "@/components/ui";
import type {
  BackupEntry,
  BackupSummary,
  BackupVerify,
  BackupsResponse,
} from "@/types";

export function BackupsPage() {
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle("备份");

  const backups = useAsync(
    () => api.get<BackupsResponse>("/v1/backups", token),
    [token],
  );

  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [verified, setVerified] = useState<BackupVerify | null>(null);

  async function createBackup() {
    setBusy(true);
    try {
      const summary = await api.post<BackupSummary>("/v1/backups", token);
      setConfirming(false);
      backups.reload();
      toast.push(
        `备份已完成（${formatBytes(summary.bytes)}，完整性 ${summary.integrity}）`,
      );
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function verify(entry: BackupEntry) {
    try {
      const result = await api.get<BackupVerify>(
        `/v1/backups/${encodeURIComponent(entry.name)}/verify`,
        token,
      );
      setVerified(result);
    } catch (error) {
      toast.push(errorMessage(error), "error");
    }
  }

  const data = backups.data;
  const rows = data?.backups ?? [];
  const totalBytes = rows.reduce((sum, entry) => sum + entry.bytes, 0);

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="备份"
        actions={
          <>
            <Button
              variant="utility"
              icon={RefreshCw}
              onClick={backups.reload}
              loading={backups.loading}
            >
              刷新
            </Button>
            <Button
              variant="primary"
              icon={DatabaseBackup}
              onClick={() => setConfirming(true)}
            >
              立即备份
            </Button>
          </>
        }
      />

      {backups.error ? (
        <ErrorBanner message={backups.error} onRetry={backups.reload} />
      ) : (
        <div className="space-y-4">
          <Card className="overflow-hidden">
            <div className="grid grid-cols-2 gap-px bg-hairline lg:grid-cols-4">
              <div className="bg-surface px-5 py-4">
                <div className="text-[12px] text-ink-muted">自动备份</div>
                <div className="mt-2 text-[20px] font-semibold leading-tight text-ink">
                  {data ? (data.enabled ? "已开启" : "未开启") : "—"}
                </div>
                <div className="mt-1 text-[12px] text-ink-faint">
                  {data?.enabled ? `每 ${data.interval_hours} 小时` : "设置 BACKUP_ENABLED=1 开启"}
                </div>
              </div>
              <div className="bg-surface px-5 py-4">
                <div className="text-[12px] text-ink-muted">保留份数</div>
                <div className="mt-2 text-[20px] font-semibold leading-tight text-ink tabular-nums">
                  {data ? data.keep : "—"}
                </div>
                <div className="mt-1 text-[12px] text-ink-faint">超出后自动清理最旧备份</div>
              </div>
              <div className="bg-surface px-5 py-4">
                <div className="text-[12px] text-ink-muted">现有备份</div>
                <div className="mt-2 text-[20px] font-semibold leading-tight text-ink tabular-nums">
                  {rows.length}
                </div>
                <div className="mt-1 text-[12px] text-ink-faint tabular-nums">{formatBytes(totalBytes)}</div>
              </div>
              <div className="bg-surface px-5 py-4">
                <div className="text-[12px] text-ink-muted">存放位置</div>
                <div className="mt-2 truncate font-mono text-[13px] font-medium leading-6 text-ink" title={data?.root ?? undefined}>
                  {data?.root ?? "—"}
                </div>
                <div className="mt-1 font-mono text-[12px] text-ink-faint">BACKUP_DIR</div>
              </div>
            </div>
          </Card>

          <Card className="overflow-hidden">
            <CardHeader
              title="备份记录"
              action={
                verified ? (
                  <Badge
                    tone={
                      verified.integrity === "ok"
                        ? "green"
                        : verified.integrity === "skipped"
                          ? "neutral"
                          : "red"
                    }
                  >
                    {verified.name}：{verified.integrity}
                  </Badge>
                ) : null
              }
            />
            {backups.loading ? (
              <LoadingRows rows={3} columns={4} />
            ) : !rows.length ? (
              <EmptyState
                icon={DatabaseBackup}
                title="创建首份备份"
                description="立即备份一次，或开启自动备份让服务端定时执行。"
              />
            ) : (
              <div className="overflow-x-auto">
                <table className="table-shell">
                  <thead>
                    <tr>
                      <th>名称</th>
                      <th>大小</th>
                      <th>完整性</th>
                      <th className="hidden lg:table-cell">创建时间</th>
                      <th className="w-[110px]">操作</th>
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((entry) => (
                      <tr key={entry.name}>
                        <td>
                          <div className="flex items-center gap-2">
                            <span className="font-mono text-[12px] text-ink">
                              {entry.name}
                            </span>
                            {entry.encrypted ? (
                              <Badge tone="purple">加密</Badge>
                            ) : null}
                          </div>
                        </td>
                        <td className="whitespace-nowrap text-[12px] text-ink-muted">
                          {formatBytes(entry.bytes)}
                        </td>
                        <td>
                          <Badge
                            tone={
                              entry.integrity === "ok"
                                ? "green"
                                : entry.integrity
                                  ? "red"
                                  : "neutral"
                            }
                          >
                            {entry.integrity ?? "未记录"}
                          </Badge>
                        </td>
                        <td className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                          {formatDate(entry.created_at)}
                        </td>
                        <td>
                          <button
                            type="button"
                            onClick={() => verify(entry)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                            title="校验备份内的数据库"
                          >
                            <ShieldCheck size={16} strokeWidth={1.5} />
                            校验
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </Card>

          <div className="flex items-start gap-2 rounded-lg border border-hairline bg-canvas px-3 py-3 text-[12px] text-ink-muted">
            <Terminal size={16} strokeWidth={1.5} className="mt-1 shrink-0" />
            <div className="min-w-0 break-words">
              恢复备份时，暂停服务后运行{" "}
              <code className="font-mono text-ink">
                wency-admin restore --from &lt;备份目录&gt; --confirm
              </code>{" "}
              （设置 <code className="font-mono text-ink">ADMIN_RESTORE_CONFIRM=1</code>
              ）在原位置替换数据库。加密归档需要同一个{" "}
              <code className="font-mono text-ink">BACKUP_KEY</code>。
            </div>
          </div>
        </div>
      )}

      <ConfirmDialog
        open={confirming}
        onClose={() => setConfirming(false)}
        onConfirm={createBackup}
        title="立即创建备份？"
        message={
          <>
            服务端会对数据库做一次一致性快照（VACUUM INTO），并复制数据目录与插件目录。
            大型仓库通常需要几十秒。
          </>
        }
        confirmLabel="开始备份"
        loading={busy}
      />
    </div>
  );
}
