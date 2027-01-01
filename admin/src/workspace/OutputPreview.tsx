import { tr } from "@/i18n";
import { useEffect, useRef, useState } from "react";
import { Link, useParams } from "react-router-dom";
import { ChevronDown, Copy, Download, ExternalLink, FileText, FolderOpen, Loader2, PencilLine } from "lucide-react";
import { api, downloadFile, fileBlob, formatBytes } from "@/api";
import { useAuth } from "@/auth";
import { useAsync, useDocumentTitle } from "@/hooks";
import { desktop, windowDragRegion } from "@/desktop/bridge";
import { ErrorBanner, useToast } from "@/components/ui";
import { Tabs, type TabOption } from "@/components/primitives";
import { enterMenu } from "@/components/motion";
import type { Attachment, FileText as ExtractedText } from "@/types";
import type { TaskReview } from "@/api-types/TaskReview";
import { FileMarkdown, FilePreview } from "./FileCheck";
import { ReviewPreview } from "./ReviewPreview";
import { reasonNames } from "./reviewText";
import { codeFile, type EditChoice } from "./reviewTargets";
import { useAction } from "./useAction";
import "./review.css";

type Mode = "preview" | "source" | "diff";
type PreviewProps = {
  token: string; turn: string | null; fileKey: string; name?: string; attachment?: Attachment;
  review?: string | null; known?: TaskReview; refresh?: () => void; edit?: (choice: EditChoice) => void;
  standalone?: boolean; listedCount?: number;
};

function mediaKind(name: string, mime?: string) {
  if (/^image\/(png|jpeg|gif|webp|avif|bmp)$/.test(mime ?? "") || /\.(png|jpe?g|gif|webp|avif|bmp)$/i.test(name)) return "image";
  if (mime?.startsWith("audio/") || /\.(wav|mp3|m4a|ogg)$/i.test(name)) return "audio";
  if (mime?.startsWith("video/") || /\.(mp4|webm|mov)$/i.test(name)) return "video";
  return null;
}

function Media({ path, token, name, kind }: { path: string; token: string; name: string; kind: string }) {
  const [url, setUrl] = useState("");
  const [error, setError] = useState("");
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    let src: string;
    void fileBlob(path, token, controller.signal).then(blob => {
      if (controller.signal.aborted) return;
      src = URL.createObjectURL(blob);
      setUrl(src);
    }).catch(() => {
      if (!controller.signal.aborted) setError(tr("读取文件失败"));
    });
    return () => {
      controller.abort();
      if (src) URL.revokeObjectURL(src);
    };
  }, [path, token, attempt]);
  const failed = () => setError(tr("请下载后使用本机应用打开"));
  if (error) return <ErrorBanner message={error} onRetry={() => { setError(""); setUrl(""); setAttempt(n => n + 1); }} />;
  if (!url) return <p className="ws-review-notice" role="status">{tr("正在读取文件…")}</p>;
  return <div className="ws-output-media">
    {kind === "image" ? <img src={url} alt={name} onError={failed} /> :
      kind === "audio" ? <audio controls src={url} aria-label={name} onError={failed} /> :
        <video controls src={url} aria-label={name} onError={failed} />}
  </div>;
}

function AttachmentText({ token, file, markdown }: { token: string; file: Attachment; markdown: boolean }) {
  const { data, error, reload } = useAsync(signal =>
    api.get<ExtractedText>(`/v1/files/${encodeURIComponent(file.id)}/text`, token, { limit: 20000 }, signal), [token, file.id]);
  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!data) return <p role="status" className="ws-review-notice">{tr("正在读取文件…")}</p>;
  return <>
    {data.truncated && <p className="ws-review-notice">{tr("下载查看完整文件。")}</p>}
    {markdown ? <FileMarkdown text={data.text} /> : <pre className="ws-document-preview">{data.text || tr("下载查看文件内容。")}</pre>}
  </>;
}

function FileActions({ path, token, name, link }: {
  path?: string; token: string; name: string; link?: string;
}) {
  const { run, busy, error } = useAction();
  const [open, setOpen] = useState(false);
  const group = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const toast = useToast();
  const filename = name.split("/").at(-1) || "result";
  useEffect(() => {
    if (!open) return;
    const outside = (event: Event) => {
      if (!group.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", outside);
    document.addEventListener("focusin", outside);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("focusin", outside);
    };
  }, [open]);
  function close() {
    setOpen(false);
    trigger.current?.focus({ preventScroll: true });
  }
  function save(mode?: "open" | "reveal" | "text") {
    if (open) close();
    void run(async () => {
      if (!path) return;
      if (mode && desktop) return desktop.save(await fileBlob(path, token), filename, mode);
      await downloadFile(path, token, filename);
    });
  }
  return <>
    <div className="ws-open-actions" ref={group} onKeyDown={event => {
      if (open && event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        close();
      }
    }}>
      {path && <button type="button" className="ws-icon" aria-label={tr("下载")} title={tr("下载")} disabled={busy} onClick={() => save()}>
        {busy ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> : <Download size={16} strokeWidth={1.5} />}
      </button>}
      {(link || desktop) && <button type="button" ref={trigger} aria-expanded={open} disabled={busy} onClick={() => setOpen(!open)}>
        {tr("打开方式")}<ChevronDown size={16} strokeWidth={1.5} />
      </button>}
      {open && <div className="ws-open-menu" ref={enterMenu}>
        {link && !desktop && <Link to={link} target="_blank" rel="noopener noreferrer" onClick={close}>
          <ExternalLink size={16} strokeWidth={1.5} />{tr("在新标签页打开")}</Link>}
        {desktop && path && /\.(txt|md|markdown|csv|tsv|pdf|docx|xlsx|pptx|png|jpe?g|gif|webp|avif|bmp|mp3|m4a|wav|mp4|mov|json)$/i.test(name) &&
          <button type="button" onClick={() => save("open")}><ExternalLink size={16} strokeWidth={1.5} />{tr("保存并用默认应用打开")}</button>}
        {desktop && path && (codeFile(name) || /\.(txt|md|markdown|csv|tsv|log)$/i.test(name)) &&
          <button type="button" onClick={() => save("text")}><FileText size={16} strokeWidth={1.5} />{tr("保存并用「文本编辑」打开")}</button>}
        {desktop && path && <button type="button" onClick={() => save("reveal")}><FolderOpen size={16} strokeWidth={1.5} />{tr("保存并在访达中显示")}</button>}
        <button type="button" onClick={() => {
          close();
          void run(async () => {
            await navigator.clipboard.writeText(name);
            toast.push(name === filename ? tr("已复制文件名") : tr("已复制路径"));
          });
        }}><Copy size={16} strokeWidth={1.5} />{name === filename ? tr("复制文件名") : tr("复制路径")}</button>
      </div>}
    </div>
    {error && <ErrorBanner message={error} />}
  </>;
}

export default function OutputPreview({ token, turn, fileKey, name, attachment, edit, known, refresh, review, standalone, listedCount }: PreviewProps) {
  const base = "/v1/turns/" + encodeURIComponent(turn ?? "") + "/review";
  const query = useAsync(signal => !known && turn ? api.get<TaskReview>(base, token, undefined, signal) : Promise.resolve(null),
    [base, token, !!known]);
  const data = known ?? query.data;
  const file = data?.files.find(f => f.key === fileKey);
  const reload = refresh ?? query.reload;
  const [mode, setMode] = useState<Mode>("preview");
  const label = file?.path ?? name ?? tr("文件预览");
  const title = label.split("/").at(-1);
  const deleted = file?.kind === "deleted";
  const available = file?.can_download ?? !!attachment;
  const path = !available ? undefined : fileKey.startsWith("file-") ? "/v1/files/" + encodeURIComponent(fileKey.slice(5)) :
    base + "/files/" + encodeURIComponent(fileKey) + "/download";
  const link = turn ? "/files/preview/" + encodeURIComponent(turn) + "/" + encodeURIComponent(fileKey) :
    attachment && "/files/preview/" + encodeURIComponent(attachment.id);
  const media = mediaKind(label, attachment?.mime);
  const markdown = /\.(md|markdown)$/i.test(label);
  const diff = !!file?.can_diff && (mode === "diff" || !available);
  const tabs: TabOption<Mode>[] = [];
  if (available) tabs.push({ value: "preview", label: tr("预览") });
  if (available && markdown && (file?.can_preview ?? true)) tabs.push({ value: "source", label: tr("源码") });
  if (file?.can_diff) tabs.push({ value: "diff", label: tr("查看差异") });
  const revise = edit && file?.can_select && data ? (location?: string, sha256?: string) =>
    edit({ key: file.key, location, source: data, sha256 }) : undefined;
  const Heading = standalone ? "h1" : "h2";
  const size = file?.size ?? attachment?.size;
  return <>
    <header className="ws-output-heading" {...windowDragRegion}>
      <Heading title={label}>{title}</Heading>
      <FileActions path={path} token={token} name={label} link={standalone ? undefined : link} />
    </header>
    <div className="ws-output-tools">
      {tabs.length > 1 && <Tabs items={tabs} value={diff ? "diff" : mode} onChange={setMode} ariaLabel={tr("文件视图")} />}
      {deleted ? <span>{tr("已删除")}</span> : size != null && <span>{formatBytes(size)}</span>}
      {revise && <button type="button" aria-label={tr("修改 ") + label} onClick={() => revise()}><PencilLine size={16} strokeWidth={1.5} />{tr("修改")}</button>}
    </div>
    <div className="ws-review ws-output-preview" key={diff ? "diff" : "file"}>
      {query.error ? <ErrorBanner message={query.error} onRetry={reload} /> :
        turn && !data ? <p className="ws-review-notice" role="status">{tr("正在打开这一版…")}</p> :
        media && path && !diff ? <Media kind={media} path={path} token={token} name={label} /> :
        turn && file && (available || diff) ?
          <ReviewPreview key={String(diff)} turn={turn} file={file} base={base} token={token} refresh={reload}
            initialDiff={diff} markdown={markdown && mode === "preview"} revise={revise} compact /> :
        attachment && !file ? <FilePreview name={attachment.name} source={{ kind: "upload", id: attachment.id, key: null, sha256: attachment.sha256 }} compact>
          <AttachmentText token={token} file={attachment} markdown={markdown && mode === "preview"} />
        </FilePreview> :
        <div className="ws-review-notice" role="status">
          {file?.reason && reasonNames[file.reason] || tr("这一版已失效")}
          <button type="button" className="up-link" onClick={reload}>{tr("重新读取")}</button>
        </div>}
      {data && <footer className="ws-file-evidence">
        {review && listedCount !== undefined && data.files.length > listedCount &&
          <Link className="up-link" to={review}>{tr("查看全部 {0} 个文件", data.files.length)}</Link>}
        {data.shared && file?.kind !== "attachment" && <span>{tr("共享工作区 · 期间变化")}</span>}
        {data.checks.length > 0 && <details className="ws-output-checks">
          <summary>{tr("自动检查 · {0} 项", data.checks.length)}</summary>
          {data.checks.map((check, i) => <div key={i}>
            <code>{check.command}</code> · {check.summary}
            {check.version && <span>{tr(" · 受检版本 ")}<code title={check.version}>{check.version.slice(0, 12)}</code>
              {data.version && check.version !== data.version && tr(" · 属于先前内容")}</span>}
          </div>)}
        </details>}
      </footer>}
    </div>
  </>;
}

export function FilePage() {
  const { token, me } = useAuth();
  const { id = "", key } = useParams();
  const { data, error, reload } = useAsync(signal => key ? Promise.resolve(null) :
    api.get<Attachment[]>("/v1/files", token!, { id, limit: 1 }, signal), [id, key, token]);
  const file = data?.find(item => item.id === id);
  useDocumentTitle(file?.name ?? tr("文件预览"));
  return <main className="ws-file-page">
    {error ? <ErrorBanner message={error} onRetry={reload} /> :
      key && !me?.task_review_enabled ? <h1>{tr("当前账号尚未开启文件审阅")}</h1> :
      key || file ? <OutputPreview key={key ?? id} turn={key ? id : null} fileKey={key ?? "file-" + id}
        attachment={file} name={file?.name} token={token!} standalone /> :
        <h1>{data ? tr("文件已失效，请从原回复重新打开") : tr("正在读取文件…")}</h1>}
  </main>;
}
