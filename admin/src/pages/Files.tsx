import { animateList } from "@/components/listMotion";
import { FilePages, useFilePage } from "@/workspace/FileList";
import { HubHeader } from "@/workspace/HubTabs";
import { useDevMode } from "@/devMode";
import { useListParams, useListReturn } from "@/useListParams";
import { Discovery, FindField } from "@/workspace/Discovery";
import { Link, useSearchParams } from "react-router-dom";
import { checkable, FilePreview } from "@/workspace/FileCheck";
import { useRef, useState } from "react";
import {
  Download,
  FileText,
  FolderOpen,
  Pin,
  RefreshCw,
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
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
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
  if (lower.startsWith("image/") || /^(png|jpe?g|gif|webp|svg|avif)$/.test(ext)) return "图片";
  if (lower.startsWith("audio/") || /^(mp3|wav|m4a|ogg|flac)$/.test(ext)) return "音频";
  if (lower.startsWith("video/") || /^(mp4|webm|mov)$/.test(ext)) return "视频";
  if (lower.includes("pdf") || ext === "pdf") return "PDF";
  if (lower.includes("spreadsheet") || lower.includes("excel") || /^(csv|xlsx?|tsv)$/.test(ext)) return "表格";
  if (lower.includes("presentation") || lower.includes("powerpoint") || /^(pptx?)$/.test(ext)) return "演示文稿";
  if (lower.includes("wordprocessing") || lower.includes("msword") || /^(docx?)$/.test(ext)) return "文档";
  if (/^(md|markdown)$/.test(ext)) return "Markdown";
  if (/^(json|ya?ml|toml|xml|ts|tsx|js|jsx|py|rs|go|java|css|html|sh|sql)$/.test(ext)) return "代码";
  if (lower.startsWith("text/") || ext === "txt") return "文本";
  if (/^(zip|tar|gz|7z|rar)$/.test(ext)) return "压缩包";
  return "文件";
}

export function FilesPage() {
  const { devMode } = useDevMode();
  const { token: authToken,me } = useAuth();
  const inspect = me?.capabilities?.includes("file_review") && document.documentElement.dataset.app === "workspace";
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle("文件");
  const inputRef = useRef<HTMLInputElement | null>(null);

  const { params, term, page: index, go, update: setParams } = useListParams();
  const back = useListReturn(["/files", "/search"]);
  const scope = params.get("view");
  const pinned = scope === "saved" || params.get("pinned") === "true";
  const view = scope === "file" || scope === "result" ? scope : "";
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
  const searchView = !selected && (view !== "" || pinned);
  const documents = me?.capabilities.some(k => ["webdav_documents", "document_history"].includes(k));
  const [revision, setRevision] = useState(0);
  const page = selected ? 0 : index;
  const files = useFilePage(token, term, page, selected, !searchView);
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
      toast.push("请选择 50 MB 以内的文件", "error");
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
      if (page || term || selected || searchView) {
        setParams({});
      } else files.reload();
      if (stored.text_available) {
        toast.push(`${stored.name} 已上传，已提取文本`);
      } else if (stored.text_note) {
        toast.push(`${stored.name} 已上传：${stored.text_note}`, "error");
      } else {
        toast.push(`${stored.name} 已上传`);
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
      toast.push("文件已删除");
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
      <HubHeader
        group="library"
        title="文件"
        actions={
          <>
            {documents && <Link className="app-link mr-1 text-action" to="/files/deliveries">文档投递</Link>}
            <Button variant="utility" icon={RefreshCw} aria-label="刷新" title="刷新"
              onClick={searchView ? () => setRevision(n => n + 1) : files.reload}
              loading={!searchView && files.loading} />
            <Button
              variant="primary"
              icon={Upload}
              onClick={() => inputRef.current?.click()}
              loading={uploading}
            >
              上传文件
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

      <FileViews view={view} pinned={pinned} />
      {searchView ? <Discovery key={revision} fixed={view || "saved"} /> : <>
      {selected ? <Link {...back} className="up-link">
        {back.to.pathname === "/search" ? "返回搜索结果" : back.to.search ? "返回文件列表" : "返回全部文件"}
      </Link> :
        <div className="mb-3"><FindField placeholder="搜索全部文件名" /></div>}
      {files.error ? (
        <ErrorBanner message={files.error} onRetry={files.reload} />
      ) : selected && !files.loading && !rows.length ? (
        <p>文件列表已更新，可以查看其他资料。</p>
      ) : (
        <Card className="overflow-hidden">
          {files.loading ? (
            <LoadingRows rows={4} columns={5} />
          ) : !rows.length ? (
            <EmptyState
              icon={FolderOpen}
              title={page > 0 ? "这一页的文件已更新" : term ? "没有匹配的文件" : "上传第一个文件"}
              description={!page && !term ? "单文件上限 50 MB" : undefined}
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell mobile-cards ws-file-table">
                <thead>
                  <tr>
                    <th>文件</th>
                    <th>大小</th>
                    <th className="hidden md:table-cell">类型</th>
                    <th className="hidden lg:table-cell">上传时间</th>
                    <th className="w-[210px]">操作</th>
                  </tr>
                </thead>
                <tbody ref={animateList}>
                  {rows.map((file) => (
                    <tr key={file.id}>
                      <td data-label="文件">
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
                      <td data-label="大小" className="hidden sm:table-cell whitespace-nowrap text-[12px] text-ink-muted">
                        {formatBytes(file.size)}
                      </td>
                      <td data-label="类型" className="hidden md:table-cell">
                        <span className="text-[12px] text-ink-muted" title={file.mime}>{fileTypeLabel(file.mime, file.name)}</span>
                      </td>
                      <td data-label="上传时间" className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatDate(file.created_at)}
                      </td>
                      <td data-label="操作" className="max-sm:mt-1">
                        <div className="flex items-center gap-1 max-sm:w-full max-sm:justify-between">
                          <button
                            type="button"
                            onClick={() => openPreview(file)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                            aria-label={"预览 "+file.name} title="预览文件"
                          >
                            <FileText size={16} strokeWidth={1.5} />
                            预览
                          </button>
                          <button
                            type="button"
                            onClick={() => download(file)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                            title="下载原文件"
                          >
                            <Download size={16} strokeWidth={1.5} />
                            下载
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(file)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px] text-danger"
                            title="删除文件"
                          >
                            <Trash2 size={16} strokeWidth={1.5} />
                            删除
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
      </>}
      <Modal
        open={Boolean(preview || inspecting)}
        onClose={closePreview}
        title={inspecting ? "文件预览" : preview ? `提取的文本 · ${preview.name}` : "提取的文本"}
        width="max-w-3xl"
        footer={
          <Button variant="primary" onClick={closePreview}>
            关闭
          </Button>
        }
      >
        {inspecting && inspectedFile && <Button className="mb-3" loading={previewing}
          onClick={() => preview ? setPreview(null) : void openPreview(inspectedFile,true)}>
          {preview ? "返回文件预览" : "查看提取的文本"}
        </Button>}
        {inspecting && preview?.file_id !== inspecting ? <FilePreview key={inspecting} name={inspectedFile?.name ?? ""}
          source={{kind:"upload",id:inspecting,key:null,sha256:params.get("sha")}} /> : preview ? (
          <div className="space-y-2">
            <div className="flex flex-wrap items-center gap-2 text-[12px] text-ink-muted">
              <span>{preview.mime}</span>
              {devMode && inspectedFile && <details><summary>SHA-256</summary><code className="break-all">{inspectedFile.sha256}</code></details>}
              <span>
                {preview.total_chars.toLocaleString("zh-CN")} 字符
                {preview.truncated ? "（已截断）" : ""}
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
        <div className="mt-2 text-[12px] text-ink-faint">正在读取文本…</div>
      ) : null}

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={() => deleteTarget && remove(deleteTarget)}
        title="删除文件？"
        message={
          <>
            文件{" "}
            <strong className="font-semibold text-ink">{deleteTarget?.name}</strong>{" "}
            及其提取文本将被删除，历史消息会保留。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}

function FileViews({ view, pinned }: { view: string; pinned: boolean }) {
  const [params, update] = useSearchParams();
  const query = (scope: string, saved: boolean) => {
    const next = new URLSearchParams();
    if (scope) next.set("view", scope);
    if (saved) next.set("pinned", "true");
    for (const key of ["q", "since", "project"]) {
      if (key === "project" && scope === "file") continue;
      if (key !== "q" && !scope && !saved) continue;
      const value = params.get(key);
      if (value) next.set(key, value);
    }
    return next;
  };
  return <div className="ws-file-views">
    <nav className="ws-file-tabs" aria-label="文件视图">
      {[["", "全部"], ["result", "成果"], ["file", "资料"]].map(([key, name]) =>
        <Link key={key} aria-current={view === key ? "page" : undefined}
          to={{ pathname: "/files", search: query(key, pinned).toString() }}>{name}</Link>)}
    </nav>
    <button className="ws-file-pinned" type="button" aria-pressed={pinned} onClick={() => update(query(view, !pinned))}>
      <Pin size={16} strokeWidth={1.5} />已固定
    </button>
  </div>;
}
