import { tr } from "@/i18n";
import { useLayoutEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { GitBranch, Paperclip } from "lucide-react";
import { api, errorMessage } from "@/api";
import { invalidate, useAsync } from "@/hooks";
import { Button, ErrorBanner } from "@/components/ui";
import type { BranchPreview } from "@/api-types/BranchPreview";
import type { ConversationBranched } from "@/api-types/ConversationBranched";
import "./branch.css";

type Props = { id: string; seq: number; token: string; compact?: boolean };

function Preview({ id, seq, token, close, compact }: Props & { close: () => void }) {
  const base = `/v1/conversations/${encodeURIComponent(id)}`;
  const navigate = useNavigate();
  const info = useAsync(signal => api.get<BranchPreview>(base + "/branch-preview", token,
    { message_seq: seq }, signal), [base, seq, token]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const retry = useRef<{ version: string; key: string } | null>(null);
  const panel = useRef<HTMLElement>(null);
  const data = info.data;
  useLayoutEffect(() => {
    panel.current?.scrollIntoView({ block: "nearest" });
  }, [data, info.error]);
  async function create() {
    if (!data?.can_create || busy || info.loading || info.error) return;
    if (retry.current?.version !== data.version) {
      retry.current = { version: data.version, key: crypto.randomUUID() };
    }
    setBusy(true);
    setError(null);
    try {
      const result = await api.post<ConversationBranched>(base + "/branch", token, {
        redo: { message_seq: seq, version: data.version, client_msg_id: retry.current.key },
      });
      invalidate("conversations");
      if (panel.current) navigate(`/conversations/${result.id}`);
    } catch (e) {
      setError(errorMessage(e));
      info.reload();
    } finally {
      setBusy(false);
    }
  }

  return <section ref={panel} className="ws-branch-preview" aria-label={tr("分支预览")}>
    <strong>{tr("从这里分支")}</strong>
    {info.loading && <span role="status">{tr("正在核对消息和附件…")}</span>}
    {(info.error || error) && <ErrorBanner message={(info.error || error)!} onRetry={info.reload} />}
    {data && <>
      <p>{data.message_count ? tr("带入此前 {0} 条消息", data.message_count) : tr("从这条消息开始")}{tr(" · 与原对话共享工作区")}</p>
      {!compact && <div className="ws-branch-prompt">{data.prompt || tr("附件草稿")}</div>}
      {!!data.files.length && <ul>{data.files.map(file =>
        <li key={`${file.message_seq}-${file.id}`}><Paperclip size={16} strokeWidth={1.5} />
          <span>{file.name}</span><small>{file.message_seq === seq ? tr("草稿附件") : tr("历史附件")}</small></li>)}</ul>}
      {!data.can_create && <p>{tr("启用原对话和助手后即可创建草稿。")}</p>}
    </>}
    <footer>
      <Button variant="ghost" disabled={busy} onClick={close}>{tr("取消")}</Button>
      {data?.can_create && <Button variant="primary" loading={busy} disabled={info.loading || !!info.error}
        onClick={() => void create()}>{tr("创建分支")}</Button>}
    </footer>
  </section>;
}

export function BranchAction(props: Props) {
  const [open, setOpen] = useState(false);
  return <div className="ws-branch" data-compact={!!props.compact}>
    {open ? <Preview {...props} close={() => setOpen(false)} /> :
      <button type="button" aria-label={tr("从这里分支")} title={tr("从这里分支")} className="ws-branch-open"
        onClick={() => setOpen(true)}><GitBranch size={16} strokeWidth={1.5} />{!props.compact && tr("从这里分支")}</button>}
  </div>;
}
