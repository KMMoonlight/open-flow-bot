import { useRef, useState } from "react";
import {
  Download,
  FileText,
  FolderOpen,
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
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  LoadingRows,
  Modal,
  PageHeader,
  Spinner,
  useToast,
} from "@/components/ui";
import type { FileText as FileTextPayload, StoredFile } from "@/types";

const MAX_BYTES = 50 * 1024 * 1024;

export function FilesPage() {
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle("文件");
  const inputRef = useRef<HTMLInputElement | null>(null);

  const files = useAsync(() => api.get<StoredFile[]>("/v1/files", token), [token]);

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
      toast.push("文件超过 50MB 上限", "error");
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
      files.reload();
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
      files.reload();
      toast.push("文件已删除");
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function openPreview(file: StoredFile) {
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

  const rows = files.data ?? [];

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="文件"
        actions={
          <>
            <Button
              variant="utility"
              icon={RefreshCw}
              onClick={files.reload}
              loading={files.loading}
            >
              刷新
            </Button>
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

      {files.error ? (
        <ErrorBanner message={files.error} onRetry={files.reload} />
      ) : (
        <Card className="overflow-hidden">
          {files.loading ? (
            <LoadingRows rows={4} columns={5} />
          ) : !rows.length ? (
            <EmptyState
              icon={FolderOpen}
              title="还没有文件"
              description="上传 PDF、Word、Markdown 或纯文本，助手就能在对话里引用；单文件上限 50MB。"
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th>文件</th>
                    <th>大小</th>
                    <th className="hidden md:table-cell">类型</th>
                    <th className="hidden lg:table-cell">上传时间</th>
                    <th className="w-[210px]">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((file) => (
                    <tr key={file.id}>
                      <td>
                        <div className="flex items-center gap-2.5">
                          <span className="flex h-6 w-6 items-center justify-center rounded bg-canvas">
                            <FileText size={12} className="text-ink-muted" />
                          </span>
                          <div>
                            <div className="font-semibold text-ink">{file.name}</div>
                            <div className="font-mono text-[11px] text-ink-faint">
                              {file.sha256.slice(0, 16)}
                            </div>
                          </div>
                        </div>
                      </td>
                      <td className="whitespace-nowrap text-[12px] text-ink-muted">
                        {formatBytes(file.size)}
                      </td>
                      <td className="hidden md:table-cell">
                        <Badge tone="neutral">{file.mime}</Badge>
                      </td>
                      <td className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatDate(file.created_at)}
                      </td>
                      <td>
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => openPreview(file)}
                            className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px]"
                            title="查看提取的文本"
                          >
                            <FileText size={13} />
                            文本
                          </button>
                          <button
                            type="button"
                            onClick={() => download(file)}
                            className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px]"
                            title="下载原文件"
                          >
                            <Download size={13} />
                            下载
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(file)}
                            className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px] text-[#b42318]"
                            title="删除文件"
                          >
                            <Trash2 size={13} />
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

      <Modal
        open={Boolean(preview)}
        onClose={() => setPreview(null)}
        title={preview ? `提取的文本 · ${preview.name}` : "提取的文本"}
        width="max-w-3xl"
        footer={
          <Button variant="primary" onClick={() => setPreview(null)}>
            关闭
          </Button>
        }
      >
        {preview ? (
          <div className="space-y-2">
            <div className="flex flex-wrap items-center gap-2 text-[12px] text-ink-muted">
              <Badge tone="neutral">{preview.mime}</Badge>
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
            及其提取出的文本会被删除；引用它的历史消息不受影响。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}
