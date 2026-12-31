import { useState } from "react";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Select } from "@/components/ui";
import type { ProjectChoice } from "@/api-types/ProjectChoice";
import type { ProjectSelection } from "@/api-types/ProjectSelection";
import type { ProjectPreview } from "@/api-types/ProjectPreview";
import { useWorkspace } from "./WorkspaceContext";
import { useAction } from "./useAction";

interface ShareProps {
  path: string;
  token: string;
  title: string;
  from?: string;
  publish: (selection: ProjectSelection, digest: string) => Promise<void>;
  close: () => void;
}
export function ProjectShare({ path, token, title, from, publish, close }: ShareProps) {
  const { conversations } = useWorkspace();
  const [source, setSource] = useState(from ?? "");
  const [seq, setSeq] = useState(0);
  const [file, setFile] = useState<File>();
  const [snapshot, setSnapshot] = useState<{ preview: ProjectPreview; selection: ProjectSelection }>();
  const { run, busy, error } = useAction();
  const choices = useAsync(signal => source
    ? api.get<ProjectChoice[]>(path + "/sources", token, { conversation_id: source }, signal)
    : Promise.resolve([]), [token, path, source]);
  function preview() {
    return run(async () => {
      if (file && file.size > 65536) throw new Error("请选择 64 KB 以内的文本文件");
      const selection: ProjectSelection = file
        ? { file_name: file.name, file_text: await file.text() }
        : { conversation_id: source, seq };
      const preview = await api.post<ProjectPreview>(path + "/preview", token, selection);
      setSnapshot({ selection, preview });
    });
  }
  return <div className="up-stack up-divider">
    <div className="up-row up-spread">
      <h2>共享到「{title}」</h2>
      <button className="up-link" onClick={close}>取消</button>
    </div>
    {snapshot ? <>
      <small>本人预览 · {snapshot.preview.title}</small>
      <div className="up-code">{snapshot.preview.text}</div>
      <div className="up-row">
        <Button variant="primary" loading={busy} onClick={() => run(() => publish(snapshot.selection, snapshot.preview.digest))}>确认共享</Button>
        <Button disabled={busy} onClick={() => setSnapshot(undefined)}>重新选择</Button>
      </div>
    </> : <>
      <div className="up-grid">
        <label className="up-field">我的对话<Select disabled={busy} value={file ? "local" : source}
          onChange={e => { setSource(e.target.value); setFile(undefined); setSeq(0); }}>
          <option value="">选择对话</option>
          {file && <option value="local">已选择文本文件</option>}
          {from && !conversations.some(c => c.id === from) && <option value={from}>来源对话</option>}
          {conversations.map(c => <option key={c.id} value={c.id}>{c.title}</option>)}
        </Select></label>
        {source ? <label className="up-field">私聊消息<Select value={seq} disabled={busy || choices.loading} onChange={e => setSeq(+e.target.value)}>
          <option value={0}>{choices.loading ? "读取中…" : choices.data?.length ? "选择消息" : "可选择已完成的对话"}</option>
          {choices.data?.map(c => <option key={c.seq} value={c.seq}>{c.author === "user" ? "我" : "助手"} · {c.summary}</option>)}
        </Select></label> :
          <label className="up-field">文本文件 · TXT、Markdown、CSV<input aria-label="项目文本文件" type="file" accept=".txt,.md,.csv"
            disabled={busy} onChange={e => setFile(e.target.files?.[0])} /></label>}
      </div>
      <div><Button disabled={!file && !seq} loading={busy} onClick={preview}>预览内容</Button></div>
    </>}
    {(error || choices.error) && <ErrorBanner message={(error || choices.error)!}/>}
  </div>;
}
