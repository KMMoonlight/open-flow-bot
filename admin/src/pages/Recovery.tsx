import { localizedLabels, tr } from "@/i18n";
import { useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { ArrowLeft, Check, Download, History, RefreshCw, RotateCcw, Save } from "lucide-react";
import { api, downloadFile, errorMessage, formatDate } from "@/api";
import { useAsync } from "@/hooks";
import { Badge, Button, Card, ErrorBanner } from "@/components/ui";
import type { RecoveryFile } from "@/api-types/RecoveryFile";
import type { RecoveryPlan } from "@/api-types/RecoveryPlan";
import type { RecoveryHistory } from "@/api-types/RecoveryHistory";
import type { RecoveryReceipt } from "@/api-types/RecoveryReceipt";
import type { SnapshotDiff } from "@/types";

const states: Record<string, string> = localizedLabels({
  prepared: "已保存保护副本", applying: "恢复中", restored: "已恢复并核对",
  interrupted: "待核对结果", failed: "待核对结果", conflict: "工作区已更新",
});
const notes: Record<string, string> = localizedLabels({
  busy: "工作区有任务在进行，结束后可刷新预览。",
  protected: "本次涉及受保护的路径，可查看差异和下载文件。",
  coverage: "此快照提供文件核对和下载，完整快照支持恢复。",
  limits: "本次范围提供文件核对和下载。",
  capacity: "调高快照保留数量或存储额度后，可继续保存保护副本。",
  identical: "工作区与目标快照一致。",
  unavailable: "已列出快照内容，工作区就绪后可刷新预览。",
});
const actions: Record<string, string> = localizedLabels({
  overwrite: "覆盖", remove: "移除", restore: "还原", unchanged: "保留", snapshot: "快照",
});
function Version({ id }: { id: string }) {
  return <code title={id} className="text-xs">{id.slice(0, 10)}</code>;
}

function Backup({ item }: { item: RecoveryReceipt }) {
  return <Link className="inline-flex items-center gap-1 text-primary-active underline underline-offset-4"
    to={`/snapshots?restore=${item.backup_id}`}>
    {tr("保护副本 ")}<Version id={item.backup_id} />
  </Link>;
}

export function RecoveryLog({ items }: RecoveryHistory) {
  if (!items.length) return null;
  return <details className="my-5 text-xs text-ink-secondary">
    <summary className="cursor-pointer py-2 font-medium">{tr("恢复记录 · {0}", items.length)}</summary>
    {items.map(item => <div key={item.id} className="flex flex-wrap items-center gap-x-4 gap-y-2 border-b border-hairline py-3">
      <span>{formatDate(item.finished_at ?? item.created_at)}</span>
      <span>{states[item.status]}</span>
      <Link to={`/snapshots?restore=${item.target_id}`}>{tr("目标 ")}<Version id={item.target_id} /></Link>
      <Backup item={item} />
    </div>)}
  </details>;
}

function DiffContent({ base, token }: { base: string; token: string }) {
  const diff = useAsync(signal => api.get<SnapshotDiff>(base + "/diff", token, undefined, signal), [base, token]);
  if (diff.error) return <ErrorBanner message={diff.error} onRetry={diff.reload} />;
  return <pre className="max-h-80 overflow-auto rounded-lg bg-canvas p-3 text-[12px] leading-relaxed whitespace-pre-wrap break-all">
    {diff.data ? diff.data.diff || diff.data.stat || tr("已核对已跟踪文件") : tr("正在读取差异…")}
    {diff.data?.truncated && tr("\n已显示部分差异")}
  </pre>;
}

function Changes({ data, base, token }: { data: RecoveryPlan; base: string; token: string }) {
  const [error, setError] = useState<string | null>(null);
  const [diff, setDiff] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const unchanged = data.files.filter(f => f.action === "unchanged");
  const changed = data.files.filter(f => f.action !== "unchanged");
  async function download(file: RecoveryFile) {
    setError(null);
    try {
      await downloadFile(`${base}/files/${file.download_index}/download`, token, file.path.split("/").pop()!);
    } catch {
      setError(tr("请刷新预览后重新下载文件。"));
    }
  }
  function list(files: RecoveryFile[]) {
    return <ul className="max-h-[46vh] overflow-y-auto">
      {files.map(f => <li key={f.path} className="flex items-center gap-2 border-b border-hairline py-2 text-xs">
        <Badge tone={f.action === "remove" ? "orange" : f.action === "overwrite" ? "blue" : "neutral"}>
          {actions[f.action]}
        </Badge>
        <div className="min-w-0 flex-1">
          <code className="break-all whitespace-pre-wrap">{f.path}</code>
          {f.untracked && <span className="ml-2 inline-block text-ink-muted">{tr("未跟踪")}</span>}
        </div>
        {f.download_index !== null && <button type="button" className="btn btn-ghost h-8 shrink-0 gap-1 px-2"
          aria-label={tr("下载 {0}", f.path)} onClick={() => void download(f)}><Download size={16} strokeWidth={1.5} />{tr("下载")}</button>}
      </li>)}
    </ul>;
  }
  return <>
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h2 className="font-semibold">{tr("文件范围 · {0} 项", data.total)}</h2>
      <Button variant="ghost" onClick={() => setDiff(!diff)} aria-expanded={diff}>{diff ? tr("收起差异") : tr("查看差异")}</Button>
    </div>
    {diff && <DiffContent base={base} token={token} />}
    {error && <ErrorBanner message={error} />}
    {list(changed)}
    {!!unchanged.length && <details onToggle={e => setExpanded(e.currentTarget.open)}>
      <summary className="cursor-pointer py-2 text-xs">{tr("内容一致 · {0} 项", unchanged.length)}</summary>
      {expanded && list(unchanged)}
    </details>}
    {data.files.length < data.total && <p className="text-xs">{tr("已列出 {0} 项，可继续查看差异。", data.files.length)}</p>}
  </>;
}

export function Recovery({ target, label, token, onChange }: {
  target: string; label?: string; token: string; onChange: () => void;
}) {
  const base = `/v1/snapshots/${encodeURIComponent(target)}`;
  const info = useAsync(signal => api.get<RecoveryPlan>(base + "/restore-preview", token, undefined, signal), [base, token]);
  const [receipt, setReceipt] = useState<RecoveryReceipt | null>(null);
  const [pending, setPending] = useState(false);
  const lock = useRef(false);
  const [error, setError] = useState<string | null>(null);
  const data = info.data;
  const prepared = receipt?.status === "prepared";
  const done = receipt && !prepared;
  const reload = info.reload;
  useEffect(() => {
    if (!receipt || receipt.status !== "prepared") return;
    const timer = window.setTimeout(() => {
      if (lock.current) return;
      setReceipt(null);
      setError(tr("已刷新文件范围，请重新保存保护副本。"));
      reload();
    }, Math.max(0, Date.parse(receipt.expires_at) - Date.now()));
    return () => window.clearTimeout(timer);
  }, [receipt, reload]);

  function refresh() {
    if (lock.current) return;
    setReceipt(null);
    setError(null);
    reload();
    onChange();
  }
  async function submit() {
    if (lock.current || !data?.can_prepare || info.loading || info.error || done) return;
    lock.current = true;
    setPending(true);
    setError(null);
    try {
      const next = prepared
        ? await api.post<RecoveryReceipt>(base + "/restore", token, { plan_id: receipt.id, confirm: true })
        : await api.post<RecoveryReceipt>(base + "/restore-prepare", token, { version: data.version });
      setReceipt(next);
      if (next.status !== "prepared") reload();
    } catch (e) {
      setError(errorMessage(e));
      setReceipt(null);
      reload();
    } finally {
      onChange();
      setPending(false);
      lock.current = false;
    }
  }

  return <section aria-label={tr("恢复预览")} className="mx-auto max-w-3xl space-y-4 text-sm text-ink-secondary">
    <div className="flex items-center justify-between">
      <Link to="/snapshots" className="inline-flex items-center gap-2"><ArrowLeft size={16} strokeWidth={1.5} />{tr("工作区快照")}</Link>
      <Button variant="ghost" icon={RefreshCw} onClick={refresh} disabled={pending || info.loading}>{tr("刷新预览")}</Button>
    </div>
    <header className="space-y-2">
      <h1 className="text-xl font-semibold text-ink">{tr("恢复预览")}</h1>
      <p className="break-all">{tr("完整工作区 · ")}{label} <Version id={target} /></p>
      <p className="text-xs text-ink-muted">{tr("恢复工作区内的快照文件，保留对话、外部操作记录和忽略项。")}</p>
    </header>
    {(error || info.error) && <ErrorBanner message={(error || info.error)!} onRetry={refresh} />}
    {done && <Card className="flex flex-wrap items-center gap-3 p-4">
      {receipt.status === "restored" ? <Check size={18} strokeWidth={1.5} /> : <History size={18} strokeWidth={1.5} />}
      <strong role="status">{tr("{0} · {1} 项", states[receipt.status], receipt.changes)}</strong>
      <Backup item={receipt} />
    </Card>}
    {info.loading && <p role="status">{tr("正在核对完整工作区…")}</p>}
    {data && !info.loading && !info.error && <>
      <Card className="space-y-2 p-4">
        <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs">
          {["overwrite", "restore", "remove", "untracked"].map(value => {
            const count = data.files.filter(f => value === "untracked" ? f.untracked : f.action === value).length;
            return count > 0 && <span key={value}>{value === "untracked" ? tr("未跟踪") : actions[value]} {count}</span>;
          })}
          {data.ignored > 0 && <span>{tr("保留忽略项 {0}", data.ignored)}</span>}
        </div>
        <Changes key={data.version} data={data} token={token} base={base} />
      </Card>
      {!done && <div className="flex flex-wrap items-center justify-between gap-3 text-xs">
        {prepared ? <div role="status" className="space-y-2">
          <p>{tr("已保存并核对 ")}<Backup item={receipt} /></p>
          <p>{tr("本次恢复 {0} 项 · 确认有效至 {1}", receipt.changes, formatDate(receipt.expires_at))}</p>
        </div> : !data.can_prepare && <p>{notes[data.blocked ?? ""] ?? tr("可查看差异和下载快照文件。")}</p>}
        {data.can_prepare && <Button icon={prepared ? RotateCcw : Save} variant="primary"
          loading={pending} onClick={() => void submit()}>
          {prepared ? tr("确认恢复完整工作区") : tr("保存保护副本")}
        </Button>}
      </div>}
    </>}
  </section>;
}
