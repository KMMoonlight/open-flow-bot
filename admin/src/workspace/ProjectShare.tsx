import { tr } from "@/i18n";
import { useState } from "react";
import { api } from "@/api";
import { Button, ErrorBanner } from "@/components/ui";
import type { ProjectSelection } from "@/api-types/ProjectSelection";
import type { ProjectPreview } from "@/api-types/ProjectPreview";
import { useAction } from "./useAction";

interface ShareProps {
  path: string;
  token: string;
  title: string;
  publish: (selection: ProjectSelection, digest: string) => Promise<void>;
  close: () => void;
}
export function ProjectShare({ path, token, title, publish, close }: ShareProps) {
  const [file, setFile] = useState<File>();
  const [snapshot, setSnapshot] = useState<{ preview: ProjectPreview; selection: ProjectSelection }>();
  const { run, busy, error } = useAction();
  function preview() {
    return run(async () => {
      if (!file || file.size > 65536) throw new Error(tr("请选择 64 KB 以内的文本文件"));
      const selection: ProjectSelection = { file_name: file.name, file_text: await file.text() };
      const preview = await api.post<ProjectPreview>(path + "/preview", token, selection);
      setSnapshot({ selection, preview });
    });
  }
  return <div className="up-stack up-divider">
    <div className="up-row up-spread">
      <h2>{tr("共享到「{0}」", title)}</h2>
      <button className="up-link" onClick={close}>{tr("取消")}</button>
    </div>
    {snapshot ? <>
      <small>{tr("本人预览 · {0}", snapshot.preview.title)}</small>
      <div className="up-code">{snapshot.preview.text}</div>
      <div className="up-row">
        <Button variant="primary" loading={busy} onClick={() => run(() => publish(snapshot.selection, snapshot.preview.digest))}>{tr("确认共享")}</Button>
        <Button disabled={busy} onClick={() => setSnapshot(undefined)}>{tr("重新选择")}</Button>
      </div>
    </> : <>
      <div className="up-grid">
          <label className="up-link relative focus-within:ring-2">{file?.name || tr("选择文本文件")}<input className="sr-only" aria-label={tr("项目文本文件")} type="file" accept=".txt,.md,.csv"
            disabled={busy} onChange={e => setFile(e.target.files?.[0])} /></label>
      </div>
      <div><Button disabled={!file} loading={busy} onClick={preview}>{tr("预览内容")}</Button></div>
    </>}
    {error && <ErrorBanner message={error}/>}
  </div>;
}
