import { useAuth } from "@/auth";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import { ErrorBanner } from "@/components/ui";
import type { TaskReview } from "@/api-types/TaskReview";
import { checkable, Inspector, InlineCheck } from "./FileCheck";
import { ReviewPreview } from "./ReviewPreview";
import { reasonNames } from "./reviewText";
import type { EditChoice } from "./reviewTargets";
import "./review.css";

export function OutputPreview({ token, turn, fileKey, diff, edit, known }: {
  token: string; turn: string; fileKey: string; diff: boolean; edit?: (choice: EditChoice)=>void; known?:TaskReview;
}) {
  const { me } = useAuth();
  const base = "/v1/turns/" + encodeURIComponent(turn) + "/review";
  const { data, error, reload } = useAsync(signal => known ? Promise.resolve(known) :
    api.get<TaskReview>(base, token, undefined, signal), [base,token,known]);
  if (error) return <ErrorBanner message={error} onRetry={reload}/>;
  if (!data) return <p className="ws-review-notice" role="status">正在打开这一版…</p>;
  const file = data.files.find(f => f.key === fileKey);
  if (!file || !file.can_download && !file.can_diff) return <div className="ws-review-notice">
    {file?.reason && reasonNames[file.reason] || "版本已更新"} · 可在文件详情查看记录，或在对话中补充原件
    <button type="button" className="up-link" onClick={reload}>重新读取</button>
  </div>;
  const source={kind:"turn",id:turn,key:file.key,sha256:null};
  const inspect = file.can_download && me?.capabilities?.includes("file_review") && checkable(file.path);
  const revise = edit && file.can_select ? (location:string,sha256?:string) => edit({ key:file.key, location, source:data, sha256 }) : undefined;
  const doc = inspect && /\.(docx|pptx|xlsx|pdf|html?)$/i.test(file.path);
  return <div className="ws-review ws-output-preview">
    {doc ? <div className="up-page"><Inspector source={source} revise={revise} compact/></div> : <>
      <ReviewPreview file={file} base={base} token={token} refresh={reload} initialDiff={diff} revise={revise} compact/>
      {inspect && <InlineCheck name={file.path} source={source} revise={revise}/>}
    </>}
    {data.checks.length>0 && <details className="ws-output-checks"
      onToggle={event=>{ if (event.currentTarget.open) event.currentTarget.scrollIntoView({block:"nearest"}); }}>
      <summary>自动检查 · {data.checks.length} 项</summary>
      {data.checks.map((check,i)=><div key={i}>
        <code>{check.command}</code> · {check.summary}
        {check.version && <span> · 受检版本 <code title={check.version}>{check.version.slice(0,12)}</code>
          {data.version && check.version !== data.version && " · 属于先前内容"}</span>}
      </div>)}
    </details>}
  </div>;
}
