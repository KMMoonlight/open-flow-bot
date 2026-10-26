import { useState } from "react";
import { Camera, GitCompare, History, RefreshCw, RotateCcw } from "lucide-react";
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
  useToast,
} from "@/components/ui";
import type { Snapshot, SnapshotDiff } from "@/types";

export function SnapshotsPage() {
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle("工作区快照");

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
  const [restoreTarget, setRestoreTarget] = useState<Snapshot | null>(null);
  const [diff, setDiff] = useState<SnapshotDiff | null>(null);

  async function create() {
    setBusy(true);
    try {
      await api.post("/v1/snapshots", token, { label: label.trim() });
      setCreating(false);
      setLabel("");
      snapshots.reload();
      toast.push("快照已创建");
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function restore(snapshot: Snapshot) {
    setBusy(true);
    try {
      await api.post(`/v1/snapshots/${snapshot.id}/restore`, token);
      setRestoreTarget(null);
      toast.push("工作区已恢复到该快照");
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

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="工作区快照"
        actions={
          <>
            <Button
              variant="utility"
              icon={RefreshCw}
              onClick={snapshots.reload}
              loading={snapshots.loading}
            >
              刷新
            </Button>
            <Button
              variant="primary"
              icon={Camera}
              onClick={() => setCreating(true)}
            >
              新建快照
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
              title="还没有快照"
              description="快照基于 git 记录工作区状态，可以对比改动并整仓回滚。"
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th>标签</th>
                    <th>创建时间</th>
                    <th className="w-[240px]">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((snapshot) => (
                    <tr key={snapshot.id}>
                      <td>
                        <div className="font-semibold text-ink">
                          {snapshot.label || "（无标签）"}
                        </div>
                        <div className="font-mono text-[11px] text-ink-faint">
                          {snapshot.id}
                        </div>
                      </td>
                      <td className="whitespace-nowrap text-[12px] text-ink-faint">
                        {formatDate(snapshot.created_at)}
                      </td>
                      <td>
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => openDiff(snapshot)}
                            className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px]"
                          >
                            <GitCompare size={13} />
                            对比
                          </button>
                          <button
                            type="button"
                            onClick={() => setRestoreTarget(snapshot)}
                            className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px]"
                          >
                            <RotateCcw size={13} />
                            恢复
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
        title="新建快照"
        footer={
          <>
            <Button variant="ghost" onClick={() => setCreating(false)}>
              取消
            </Button>
            <Button variant="primary" onClick={create} loading={busy}>
              创建
            </Button>
          </>
        }
      >
        <Field label="标签（可选）">
          <Input
            value={label}
            onChange={(event) => setLabel(event.target.value)}
            placeholder="例如：重构前"
            maxLength={120}
          />
        </Field>
      </Modal>

      <Modal
        open={Boolean(diff)}
        onClose={() => setDiff(null)}
        title="快照对比"
        width="max-w-3xl"
        footer={
          <Button variant="primary" onClick={() => setDiff(null)}>
            关闭
          </Button>
        }
      >
        {diff ? (
          <div className="space-y-2">
            <div className="flex flex-wrap items-center gap-2">
              <Badge tone="neutral">当前工作区 vs 快照</Badge>
              {diff.truncated ? <Badge tone="orange">已截断</Badge> : null}
              {diff.untracked.length ? (
                <Badge tone="blue">{diff.untracked.length} 个未跟踪文件</Badge>
              ) : null}
            </div>
            <pre className="max-h-[52vh] overflow-auto rounded-lg border border-hairline bg-canvas p-3 font-mono text-[11px] leading-relaxed whitespace-pre-wrap text-ink-secondary">
              {diff.diff || diff.stat || "没有差异"}
            </pre>
            {diff.untracked.length ? (
              <div className="text-[12px] text-ink-muted">
                未跟踪：
                <span className="font-mono text-ink">
                  {" "}
                  {diff.untracked.slice(0, 20).join("、")}
                </span>
              </div>
            ) : null}
          </div>
        ) : null}
      </Modal>

      <ConfirmDialog
        open={Boolean(restoreTarget)}
        onClose={() => setRestoreTarget(null)}
        onConfirm={() => restoreTarget && restore(restoreTarget)}
        title="恢复到这个快照？"
        message={
          <>
            工作区会被回滚到{" "}
            <strong className="font-semibold text-ink">
              {restoreTarget?.label || restoreTarget?.id}
            </strong>{" "}
            的状态，之后的未提交改动会丢失。
          </>
        }
        confirmLabel="恢复"
        danger
        loading={busy}
      />
    </div>
  );
}
