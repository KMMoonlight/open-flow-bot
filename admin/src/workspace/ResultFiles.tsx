import { tr } from "@/i18n";
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { ChevronRight, FileCode, FileImage, FileSpreadsheet, FileText, FileVideo, FileAudio } from "lucide-react";
import { Link } from "react-router-dom";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import { ErrorBanner } from "@/components/ui";
import type { TaskReview } from "@/api-types/TaskReview";
import type { ChatOutput } from "@/api-types/ChatOutput";
import type { Message } from "@/types";
import { useFileList } from "./FileDrawer";
import { codeFile, orderedOutputs, workspaceFiles, type EditChoice } from "./reviewTargets";

const OutputPreview = lazy(() => import("./OutputPreview"));

type FileProps = {
  message: Message; token: string; review: string | null;
  onReply?: (message: Message, choice: EditChoice) => void;
};

export function WorkspaceChanges(props: FileProps) {
  const { message, token, review } = props;
  const root = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    const observer = new IntersectionObserver(entries => {
      if (!entries.some(entry => entry.isIntersecting)) return;
      setVisible(true);
      observer.disconnect();
    }, { rootMargin: "400px" });
    observer.observe(root.current!);
    return () => observer.disconnect();
  }, []);
  const base = `/v1/turns/${encodeURIComponent(message.turn_id!)}/review`;
  const { data, error, reload } = useAsync(signal => visible
    ? api.get<TaskReview>(base, token, undefined, signal) : Promise.resolve(null), [visible, base, token]);
  const files = data && orderedOutputs(workspaceFiles(data), message.content);
  return <div ref={root} className="ws-workspace-files">
    {error ? <ErrorBanner message={error} onRetry={reload} /> :
      !files ? <p role="status">{tr("正在读取文件列表…")}</p> :
      files.length ? <ResultFiles {...props} files={files} known={data} refresh={reload} /> :
      review && <Link className="ws-delivery-link" to={review}>{tr("查看文件记录")}</Link>}
  </div>;
}

function fileIcon(path: string) {
  if (codeFile(path)) return FileCode;
  if (/\.(csv|xlsx?|tsv)$/i.test(path)) return FileSpreadsheet;
  if (/\.(png|jpe?g|gif|webp|avif|bmp)$/i.test(path)) return FileImage;
  if (/\.(mp4|webm|mov)$/i.test(path)) return FileVideo;
  if (/\.(wav|mp3|m4a|ogg)$/i.test(path)) return FileAudio;
  return FileText;
}

export function ResultFiles({ message, token, files, review, onReply, known, refresh }: FileProps & {
  files: ChatOutput[]; known?: TaskReview; refresh?: () => void;
}) {
  const { current, open, close, drawer } = useFileList();
  const selected = files.find(file => file.key === current?.key);
  const counts = new Map<string, number>();
  for (const file of files) {
    const name = file.path.split("/").at(-1)!;
    counts.set(name, (counts.get(name) ?? 0) + 1);
  }
  const attachment = message.attachments?.find(file => "file-" + file.id === selected?.key);
  return <>
    {message.delivery === "partial" && <strong className="ws-partial-result">{tr("已保存的部分结果")}</strong>}
    <ul className="ws-result-files" aria-label={tr("回复文件")}>
      {files.map(file => {
        const Icon = fileIcon(file.path);
        const active = selected === file;
        const name = file.path.split("/").at(-1)!;
        const duplicate = counts.get(name)! > 1;
        return <li key={file.key}>
          <button type="button" className="ws-output" title={file.path} aria-expanded={active}
            aria-controls={active ? "reply-file-drawer" : undefined} onClick={event => open(file.key, event.currentTarget)}>
            <Icon size={16} strokeWidth={1.5} aria-hidden="true" />
            <span>{duplicate ? file.path : name}</span>
            {file.kind === "deleted" && <small>{tr("已删除")}</small>}
            <ChevronRight size={16} strokeWidth={1.5} aria-hidden="true" />
          </button>
        </li>;
      })}
    </ul>
    {selected && drawer(<Suspense fallback={<p role="status" className="ws-review-notice">{tr("正在打开预览…")}</p>}>
      <OutputPreview key={selected.key} token={token} turn={review ? message.turn_id : null} fileKey={selected.key}
        name={selected.path} attachment={attachment} known={known} refresh={refresh} review={review} listedCount={files.length}
        edit={onReply ? choice => { close(); onReply(message, choice); } : undefined} />
    </Suspense>)}
  </>;
}
