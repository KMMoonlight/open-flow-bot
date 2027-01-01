import { tr } from "@/i18n";
import { useState } from "react";
import { ArrowLeft, Download, FileText, Pin, PinOff, Plus } from "lucide-react";
import { errorMessage, formatBytes, formatDate } from "@/api";
import { Tabs } from "@/components/primitives";
import { Button, ConfirmDialog, ErrorBanner, Input, Modal } from "@/components/ui";
import { useAsync, useDebounced } from "@/hooks";
import type { SharedFile } from "@/api-types/SharedFile";
import type { TeamFile } from "@/api-types/TeamFile";
import { FilePages } from "./FileList";
import { teamFiles, type FileFilter } from "./teamFileClient";
import { useProgressRefresh } from "./useProgressRefresh";

const filters = [
  { value: "all", get label() { return tr("全部文件"); } },
  { value: "mine", get label() { return tr("我发送的"); } },
  { value: "pinned", get label() { return tr("已固定"); } },
] as const;

type Detail = { view: "preview"; file: TeamFile } | { view: "source"; file: SharedFile };

export function TeamFiles({ base, token, initial, canSend, canManage, close, attach, withdrawn }: {
  base: string;
  token: string;
  initial: TeamFile | null;
  canSend: boolean;
  canManage: boolean;
  close: () => void;
  attach: (file: TeamFile) => string | null;
  withdrawn: (id: string) => void;
}) {
  const client = teamFiles(base, token);
  const [detail, setDetail] = useState<Detail | null>(initial ? { view: "preview", file: initial } : null);
  const [filter, setFilter] = useState<FileFilter>("all");
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [remove, setRemove] = useState<SharedFile | null>(null);
  const q = useDebounced(query.trim(), 180);
  const showing = !detail;
  const list = useAsync(signal => showing ? client.list(filter, q, page, signal) : Promise.resolve([]),
    [base, token, filter, q, page, showing]);
  useProgressRefresh(list.reload, list.loading, showing && !list.error ? 4000 : 0);
  const waiting = q !== query.trim() || (!list.data && list.loading);
  const rows = (list.data ?? []).slice(0, 20);
  const info = useAsync(async signal => {
    if (!detail) return null;
    if (detail.view === "preview") return { text: await client.preview(detail.file.id, signal) };
    return { message: await client.source(detail.file, signal) };
  }, [base, token, detail]);
  useProgressRefresh(info.reload, info.loading, detail && !info.error ? 4000 : 0);
  const message = info.data?.message;
  const footerFile = detail && info.data && !info.error ? detail.file : null;
  async function act(action: () => Promise<unknown>) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
      setRemove(null);
      if (showing) list.reload();
    }
  }
  function add(file: TeamFile) {
    const reason = attach(file);
    if (reason) setError(reason);
    else close();
  }
  return <>
    <Modal open onClose={close} width="max-w-3xl"
      title={detail ? (detail.view === "source" ? tr("原消息") : detail.file.name) : tr("群文件")}
      footer={detail && <>
        <Button className="mr-auto" variant="ghost" icon={ArrowLeft} onClick={() => { setDetail(null); setError(null); }}>{tr("群文件")}</Button>
        {footerFile && <Button icon={Download} disabled={busy} onClick={() => void act(() => client.download(footerFile))}>{tr("下载")}</Button>}
        {canSend && footerFile && <Button variant="primary" icon={Plus} onClick={() => add(footerFile)}>{tr("添加到消息")}</Button>}
      </>}>
      {error && <ErrorBanner message={error} />}
      {detail ? info.error ? <ErrorBanner message={info.error} onRetry={info.reload} /> :
        !info.data ? <p role="status">{tr("正在读取…")}</p> :
        message ? <div className="space-y-2">
          <p className="text-meta text-ink-muted">{message.display_name} · {formatDate(message.created_at)}</p>
          <p className="whitespace-pre-wrap break-words">{message.content}</p>
          {message.files.map(file => <p key={file.id} className="break-all">{file.name} · {formatBytes(file.size)}</p>)}
        </div> : <pre className="whitespace-pre-wrap break-all text-body text-ink">{info.data.text || tr("文件内容为空")}</pre>
        : <>
        <div className="flex items-center gap-4">
          <Tabs items={filters} value={filter} ariaLabel={tr("群文件筛选")} onChange={value => { setFilter(value); setPage(0); setError(null); }} />
          <Input type="search" className="min-w-0 flex-1" value={query} maxLength={240}
            placeholder={tr("搜索群文件名")} aria-label={tr("搜索群文件名")} onChange={e => { setQuery(e.target.value); setPage(0); }} />
        </div>
        {list.error ? <ErrorBanner message={list.error} onRetry={list.reload} /> :
          waiting ? <p className="py-6 text-center text-ink-muted" role="status">{tr("正在读取群文件…")}</p> :
          <div className="mt-3 divide-y divide-hairline">
            {!rows.length && <p className="py-8 text-center text-body text-ink-muted">
              {q || page ? tr("没有匹配的群文件") : filter === "pinned" ? tr("还没有固定的群文件") :
                filter === "mine" ? tr("你还没有发送文件") : tr("群成员在聊天中发送的文件会显示在这里。")}
            </p>}
            {rows.map(file => <div key={file.id} className="flex items-center gap-2 py-3">
              <button type="button" className="flex min-w-0 flex-1 items-center gap-3 text-left hover:text-primary-active"
                aria-label={tr("预览 {0}", file.name)} title={file.name} onClick={() => { setError(null); setDetail({ view: "preview", file }); }}>
                <FileText size={18} strokeWidth={1.5} className="shrink-0 text-ink-muted" />
                <span className="min-w-0">
                  <span className="flex items-center gap-1 text-body font-medium">
                    <span className="truncate">{file.name}</span>
                    {file.pinned && <Pin size={14} strokeWidth={1.5} aria-label={tr("已固定")} className="shrink-0" />}
                  </span>
                  <span className="mt-1 block truncate text-meta text-ink-muted">
                    {file.mine ? tr("我") : file.author} · {formatDate(file.created_at)} · {formatBytes(file.size)}
                  </span>
                </span>
              </button>
              <Button size="sm" variant="ghost" onClick={() => { setError(null); setDetail({ view: "source", file }); }}>{tr("查看原消息")}</Button>
              <Button size="sm" variant="ghost" disabled={busy} onClick={() => void act(() => client.download(file))}>{tr("下载")}</Button>
              {canSend && <>
                <Button size="sm" variant="ghost" disabled={busy} icon={file.pinned ? PinOff : Pin}
                  aria-label={file.pinned ? tr("取消固定") : tr("固定")} title={file.pinned ? tr("取消固定") : tr("固定")}
                  onClick={() => void act(() => client.pin(file))} />
                {(file.mine || canManage) && <Button size="sm" variant="ghost" disabled={busy} onClick={() => setRemove(file)}>{tr("撤回")}</Button>}
                <Button size="sm" onClick={() => add(file)}>{tr("添加到消息")}</Button>
              </>}
            </div>)}
            <FilePages page={page} more={(list.data?.length ?? 0) > 20} go={setPage} />
          </div>}
      </>}
    </Modal>
    <ConfirmDialog open={!!remove} title={tr("撤回群文件？")} danger confirmLabel={tr("撤回")} loading={busy}
      message={tr("「{0}」将从群文件中移除，所有群消息里的附件链接都会失效。本机原件和已下载的副本会保留。", remove?.name)}
      onClose={() => setRemove(null)} onConfirm={() => remove && void act(async () => {
        await client.withdraw(remove.id);
        withdrawn(remove.id);
        if (page && rows.length === 1) setPage(page - 1);
      })} />
  </>;
}
