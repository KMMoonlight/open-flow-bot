import { tr, translateLabel } from "@/i18n";
import { useSearchParams } from "react-router-dom";
import { Recovery, RecoveryLog } from "./Recovery";
import type { RecoveryHistory } from "@/api-types/RecoveryHistory";
import { useState } from "react";
import { Camera, GitCompare, History, RefreshCw, RotateCcw } from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  PageHeader,
  Badge,
  Button,
  Card,
  EmptyState,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
  useToast,
} from "@/components/ui";
import type { Snapshot, SnapshotDiff } from "@/types";

const automaticLabels = new Map([
  ["initial", "工作区起点"], ["snapshot", "工作区快照"], ["manual snapshot", "手动快照"],
  ["task start", "任务开始前"], ["task end", "任务结束时"],
  ["before verification", "验证前"], ["after verification", "验证后"],
  ["before shell", "执行命令前"], ["before risky shell", "执行高风险命令前"],
  ["before execute_code", "运行代码前"], ["before write_file", "写入文件前"],
  ["before binary write", "写入二进制文件前"], ["before patch", "应用补丁前"],
  ["before delete", "删除前"], ["before move", "移动前"], ["before mkdir", "创建文件夹前"],
  ["before MCP tool call", "调用 MCP 工具前"], ["before process", "启动进程前"],
  ["before risky process", "启动高风险进程前"], ["before process input", "向进程发送内容前"],
]);
function snapshotLabel(label?: string) {
  const backup = label?.match(/^恢复保护副本 · ([a-f0-9]{40}|[a-f0-9]{64})$/);
  if (backup) return tr("保护副本 · 恢复到 {0} 前", backup[1].slice(0, 10));
  const name = label && automaticLabels.get(label);
  return name ? translateLabel(name) : label || tr("工作区快照");
}

export function SnapshotsPage() {
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle(tr("工作区快照"));

  const snapshots = useAsync(
    () =>
      api
        .get<{ snapshots: Snapshot[] }>("/v1/snapshots", token, { limit: 50 })
        .then((payload) => payload.snapshots ?? []),
    [token],
  );

  const [creating, setCreating] = useState(false);
  const [label, setLabel] = useState("");
  const [busy, setBusy] = useState(false);
  const [params, setParams] = useSearchParams();
  const target = params.get("restore");
  const history = useAsync(signal => api.get<RecoveryHistory>("/v1/snapshots/recoveries", token, undefined, signal), [token]);
  const [diff, setDiff] = useState<SnapshotDiff | null>(null);

  async function create() {
    setBusy(true);
    try {
      await api.post("/v1/snapshots", token, { label: label.trim() });
      setCreating(false);
      setLabel("");
      snapshots.reload();
      toast.push(tr("快照已创建"));
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function openDiff(snapshot: Snapshot) {
    try {
      const payload = await api.get<SnapshotDiff>(
        `/v1/snapshots/${snapshot.id}/diff`,
        token,
      );
      setDiff(payload);
    } catch (error) {
      toast.push(errorMessage(error), "error");
    }
  }

  const rows = snapshots.data ?? [];
  if (target) return <Recovery key={target} target={target} label={snapshotLabel(rows.find(row => row.id === target)?.label)}
    token={token} onChange={() => { snapshots.reload(); history.reload(); }} />;

  return (
    <div className="animate-fade-up">
      <PageHeader
        title={tr("工作区快照")}
        actions={
          <>
            <Button
              variant="utility"
              icon={RefreshCw}
              onClick={() => { snapshots.reload(); history.reload(); }}
              loading={snapshots.loading}
            >
              {tr("刷新")}
            </Button>
            <Button
              variant="primary"
              icon={Camera}
              onClick={() => setCreating(true)}
            >
              {tr("新建快照")}
            </Button>
          </>
        }
      />

      {snapshots.error ? (
        <ErrorBanner message={snapshots.error} onRetry={snapshots.reload} />
      ) : (
        <Card className="overflow-hidden">
          {snapshots.loading ? (
            <LoadingRows rows={4} columns={3} />
          ) : !rows.length ? (
            <EmptyState
              icon={History}
              title={tr("创建首个快照")}
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell ws-snapshot-list">
                <thead>
                  <tr>
                    <th>{tr("标签")}</th>
                    <th>{tr("创建时间")}</th>
                    <th className="w-[240px]">{tr("操作")}</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((snapshot) => (
                    <tr key={snapshot.id}>
                      <td>
                        <div className="font-semibold text-ink" title={snapshot.label}>
                          {snapshotLabel(snapshot.label)}
                        </div>
                        <details className="text-[12px] text-ink-muted">
                          <summary className="cursor-pointer font-mono">{snapshot.id.slice(0, 8)}</summary>
                          <code className="break-all">{snapshot.id}</code>
                        </details>
                      </td>
                      <td className="whitespace-nowrap text-[12px] text-ink-faint">
                        {formatDate(snapshot.created_at)}
                      </td>
                      <td>
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => openDiff(snapshot)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                          >
                            <GitCompare size={16} strokeWidth={1.5} />
                            {tr("对比")}
                          </button>
                          <button
                            type="button"
                            onClick={() => setParams({ restore: snapshot.id })}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                          >
                            <RotateCcw size={16} strokeWidth={1.5} />
                            {tr("恢复预览")}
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
        open={creating}
        onClose={() => setCreating(false)}
        title={tr("新建快照")}
        footer={
          <>
            <Button variant="ghost" onClick={() => setCreating(false)}>
              {tr("取消")}
            </Button>
            <Button variant="primary" onClick={create} loading={busy}>
              {tr("创建")}
            </Button>
          </>
        }
      >
        <Field label={tr("标签（可选）")}>
          <Input
            value={label}
            onChange={(event) => setLabel(event.target.value)}
            placeholder={tr("例如：重构前")}
            maxLength={120}
          />
        </Field>
      </Modal>

      <Modal
        open={Boolean(diff)}
        onClose={() => setDiff(null)}
        title={tr("快照对比")}
        width="max-w-3xl"
        footer={
          <Button variant="primary" onClick={() => setDiff(null)}>
            {tr("关闭")}
          </Button>
        }
      >
        {diff ? (
          <div className="space-y-2">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-[13px] text-ink-muted">{tr("当前工作区与快照")}</span>
              {diff.truncated ? <Badge tone="orange">{tr("已截断")}</Badge> : null}
              {diff.untracked.length ? (
                <Badge tone="blue">{tr("{0} 个未跟踪文件", diff.untracked.length)}</Badge>
              ) : null}
            </div>
            <pre className="max-h-[52vh] overflow-auto rounded-lg border border-hairline bg-canvas p-3 font-mono text-[12px] leading-relaxed whitespace-pre-wrap text-ink-secondary">
              {diff.diff || diff.stat || tr("工作区与快照一致")}
            </pre>
            {diff.untracked.length ? (
              <div className="text-[12px] text-ink-muted">
                {tr("未跟踪：")}
                <span className="font-mono text-ink">
                  {" "}
                  {diff.untracked.slice(0, 20).join(tr("、"))}
                </span>
              </div>
            ) : null}
          </div>
        ) : null}
      </Modal>

      {history.data && <RecoveryLog items={history.data.items} />}
      {history.error && <ErrorBanner message={history.error} onRetry={history.reload} />}
    </div>
  );
}
