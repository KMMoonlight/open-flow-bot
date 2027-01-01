import { getLocale, tr } from "@/i18n";
import { animateList } from "@/components/listMotion";
import { FilePages, useFilePage } from "@/workspace/FileList";
import { useDevMode } from "@/devMode";
import { useListParams } from "@/useListParams";
import { Link } from "react-router-dom";
import { checkable, FilePreview } from "@/workspace/FileCheck";
import { useRef, useState } from "react";
import {
  Download,
  FileText,
  FolderOpen,
  RefreshCw,
  Search,
  Trash2,
  Upload,
} from "lucide-react";
import { useAuth } from "@/auth";
import {
  api,
  downloadFile,
  errorMessage,
  formatBytes,
  formatDate,
  uploadFile,
} from "@/api";
import { useDocumentTitle } from "@/hooks";
import {
  PageHeader,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  Input,
  LoadingRows,
  Modal,
  Spinner,
  useToast,
} from "@/components/ui";
import type { FileText as FileTextPayload, StoredFile } from "@/types";

const MAX_BYTES = 50 * 1024 * 1024;

function fileTypeLabel(mime: string, name: string): string {
  const lower = (mime || "").toLowerCase();
  const ext = name.toLowerCase().split(".").pop() ?? "";
  if (lower.startsWith("image/") || /^(png|jpe?g|gif|webp|svg|avif)$/.test(ext)) return tr("图片");
  if (lower.startsWith("audio/") || /^(mp3|wav|m4a|ogg|flac)$/.test(ext)) return tr("音频");
  if (lower.startsWith("video/") || /^(mp4|webm|mov)$/.test(ext)) return tr("视频");
  if (lower.includes("pdf") || ext === "pdf") return "PDF";
  if (lower.includes("spreadsheet") || lower.includes("excel") || /^(csv|xlsx?|tsv)$/.test(ext)) return tr("表格");
  if (lower.includes("presentation") || lower.includes("powerpoint") || /^(pptx?)$/.test(ext)) return tr("演示文稿");
  if (lower.includes("wordprocessing") || lower.includes("msword") || /^(docx?)$/.test(ext)) return tr("文档");
  if (/^(md|markdown)$/.test(ext)) return "Markdown";
  if (/^(json|ya?ml|toml|xml|ts|tsx|js|jsx|py|rs|go|java|css|html|sh|sql)$/.test(ext)) return tr("代码");
  if (lower.startsWith("text/") || ext === "txt") return tr("文本");
  if (/^(zip|tar|gz|7z|rar)$/.test(ext)) return tr("压缩包");
  return tr("文件");
}

export function FilesPage() {
  const { devMode } = useDevMode();
  const { token: authToken,me } = useAuth();
  const inspect = me?.capabilities?.includes("file_review") && document.documentElement.dataset.app === "workspace";
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle(tr("文件"));
  const inputRef = useRef<HTMLInputElement | null>(null);

  const { params, set, term, page: index, go, update: setParams } = useListParams();
  const selected = params.get("select");
  const inspecting = params.get("preview");
  function closePreview() {
    setPreview(null);
    if (inspecting) {
      const next = new URLSearchParams(params);
      next.delete("preview");
      next.delete("sha");
      setParams(next,{replace:true});
    }
  }
  const documents = me?.capabilities.some(k => ["webdav_documents", "document_history"].includes(k));
  const page = selected ? 0 : index;
  const files = useFilePage(token, term, page, selected);
  const rows = files.rows;
  const inspectedFile = rows.find(row => row.id === inspecting && (!params.has("sha") || params.get("sha")===row.sha256));

  const [uploading, setUploading] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<StoredFile | null>(null);
  const [busy, setBusy] = useState(false);
  const [preview, setPreview] = useState<FileTextPayload | null>(null);
  const [previewing, setPreviewing] = useState(false);

  async function onPick(event: React.ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file) return;
    if (file.size > MAX_BYTES) {
      toast.push(tr("请选择 50 MB 以内的文件"), "error");
      return;
    }
    setUploading(true);
    try {
      const stored = await uploadFile<{
        id: string;
        name: string;
        text_available: boolean;
        text_note: string | null;
      }>("/v1/files", token, file);
      if (page || term || selected) {
        setParams({});
      } else files.reload();
      if (stored.text_available) {
        toast.push(tr("{0} 已上传，已提取文本", stored.name));
      } else if (stored.text_note) {
        toast.push(tr("{0} 已上传：{1}", stored.name, stored.text_note), "error");
      } else {
        toast.push(tr("{0} 已上传", stored.name));
      }
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setUploading(false);
    }
  }

  async function remove(file: StoredFile) {
    setBusy(true);
    try {
      await api.delete(`/v1/files/${file.id}`, token);
      setDeleteTarget(null);
      if (selected) setParams({}, { replace: true });
      else if (page > 0 && rows.length === 1) go(page - 1);
      else files.reload();
      toast.push(tr("文件已删除"));
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function openPreview(file: StoredFile, textOnly = false) {
    if (!textOnly && inspect && checkable(file.name)) {
      const next = new URLSearchParams(params);
      next.set("preview",file.id);
      next.set("sha",file.sha256);
      setParams(next);
      return;
    }
    setPreviewing(true);
    try {
      const payload = await api.get<FileTextPayload>(
        `/v1/files/${file.id}/text`,
        token,
        { limit: 20000 },
      );
      setPreview(payload);
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setPreviewing(false);
    }
  }

  async function download(file: StoredFile) {
    try {
      await downloadFile(`/v1/files/${file.id}`, token, file.name);
    } catch (error) {
      toast.push(errorMessage(error), "error");
    }
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title={tr("文件")}
        actions={
          <>
            {documents && <Link className="app-link mr-1 text-action" to="/files/deliveries">{tr("文档投递")}</Link>}
            <Button variant="utility" icon={RefreshCw} aria-label={tr("刷新")} title={tr("刷新")}
              onClick={files.reload} loading={files.loading} />
            <Button
              variant="primary"
              icon={Upload}
              onClick={() => inputRef.current?.click()}
              loading={uploading}
            >
              {tr("上传文件")}
            </Button>
            <input
              ref={inputRef}
              type="file"
              className="hidden"
              onChange={onPick}
            />
          </>
        }
      />

      {selected ? (
        <Link to="/files" className="up-link">{tr("返回全部文件")}</Link>
      ) : (
        <div className="relative mb-3 max-w-xs">
          <Search size={16} strokeWidth={1.5} aria-hidden="true"
            className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-ink-muted" />
          <Input type="search" aria-label={tr("按文件名筛选")} placeholder={tr("按文件名筛选")} className="pl-9"
            maxLength={240} value={term} onChange={event => set("q", event.target.value)} />
        </div>
      )}
      {files.error ? (
        <ErrorBanner message={files.error} onRetry={files.reload} />
      ) : selected && !files.loading && !rows.length ? (
        <p>{tr("文件列表已更新，可以查看其他资料。")}</p>
      ) : (
        <Card className="overflow-hidden">
          {files.loading ? (
            <LoadingRows rows={4} columns={5} />
          ) : !rows.length ? (
            <EmptyState
              icon={FolderOpen}
              title={page > 0 ? tr("这一页的文件已更新") : term ? tr("没有匹配的文件") : tr("上传第一个文件")}
              description={!page && !term ? tr("单文件上限 50 MB") : undefined}
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell mobile-cards ws-file-table">
                <thead>
                  <tr>
                    <th>{tr("文件")}</th>
                    <th>{tr("大小")}</th>
                    <th className="hidden md:table-cell">{tr("类型")}</th>
                    <th className="hidden lg:table-cell">{tr("上传时间")}</th>
                    <th className="w-[210px]">{tr("操作")}</th>
                  </tr>
                </thead>
                <tbody ref={animateList}>
                  {rows.map((file) => (
                    <tr key={file.id}>
                      <td data-label={tr("文件")}>
                        <div className="flex min-w-0 items-center gap-2">
                          <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-canvas">
                            <FileText size={16} strokeWidth={1.5} className="text-ink-muted" />
                          </span>
                          <div>
                            <div className="break-all font-semibold text-ink">{file.name}</div>
                            <div className="text-[12px] font-normal text-ink-muted sm:hidden">
                              {formatBytes(file.size)} · {fileTypeLabel(file.mime, file.name)} · {formatDate(file.created_at)}
                            </div>
                          </div>
                        </div>
                      </td>
                      <td data-label={tr("大小")} className="hidden sm:table-cell whitespace-nowrap text-[12px] text-ink-muted">
                        {formatBytes(file.size)}
                      </td>
                      <td data-label={tr("类型")} className="hidden md:table-cell">
                        <span className="text-[12px] text-ink-muted" title={file.mime}>{fileTypeLabel(file.mime, file.name)}</span>
                      </td>
                      <td data-label={tr("上传时间")} className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatDate(file.created_at)}
                      </td>
                      <td data-label={tr("操作")} className="max-sm:mt-1">
                        <div className="flex items-center gap-1 max-sm:w-full max-sm:justify-between">
                          <button
                            type="button"
                            onClick={() => openPreview(file)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                            aria-label={tr("预览 ")+file.name} title={tr("预览文件")}
                          >
                            <FileText size={16} strokeWidth={1.5} />
                            {tr("预览")}
                          </button>
                          <button
                            type="button"
                            onClick={() => download(file)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                            title={tr("下载原文件")}
                          >
                            <Download size={16} strokeWidth={1.5} />
                            {tr("下载")}
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(file)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px] text-danger"
                            title={tr("删除文件")}
                          >
                            <Trash2 size={16} strokeWidth={1.5} />
                            {tr("删除")}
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

      {!files.loading && !files.error && <FilePages page={page} more={files.more} go={go} />}
      <Modal
        open={Boolean(preview || inspecting)}
        onClose={closePreview}
        title={inspecting ? tr("文件预览") : preview ? tr("提取的文本 · {0}", preview.name) : tr("提取的文本")}
        width="max-w-3xl"
        footer={
          <Button variant="primary" onClick={closePreview}>
            {tr("关闭")}
          </Button>
        }
      >
        {inspecting && inspectedFile && <Button className="mb-3" loading={previewing}
          onClick={() => preview ? setPreview(null) : void openPreview(inspectedFile,true)}>
          {preview ? tr("返回文件预览") : tr("查看提取的文本")}
        </Button>}
        {inspecting && preview?.file_id !== inspecting ? <FilePreview key={inspecting} name={inspectedFile?.name ?? ""}
          source={{kind:"upload",id:inspecting,key:null,sha256:params.get("sha")}} /> : preview ? (
          <div className="space-y-2">
            <div className="flex flex-wrap items-center gap-2 text-[12px] text-ink-muted">
              <span>{preview.mime}</span>
              {devMode && inspectedFile && <details><summary>SHA-256</summary><code className="break-all">{inspectedFile.sha256}</code></details>}
              <span>
                {tr("{0} 字符", preview.total_chars.toLocaleString(getLocale()))}
                {preview.truncated ? tr("（已截断）") : ""}
              </span>
            </div>
            <pre className="max-h-[60vh] overflow-auto rounded-lg border border-hairline bg-canvas p-3 font-mono text-[12px] leading-relaxed whitespace-pre-wrap text-ink-secondary">
              {preview.text}
            </pre>
          </div>
        ) : (
          <Spinner />
        )}
      </Modal>

      {previewing ? (
        <div className="mt-2 text-[12px] text-ink-faint">{tr("正在读取文本…")}</div>
      ) : null}

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={() => deleteTarget && remove(deleteTarget)}
        title={tr("删除文件？")}
        message={
          <>
            {tr("文件")}{" "}
            <strong className="font-semibold text-ink">{deleteTarget?.name}</strong>{" "}
            {tr("及其提取文本将被删除，历史消息会保留。")}
          </>
        }
        confirmLabel={tr("删除")}
        danger
        loading={busy}
      />
    </div>
  );
}
