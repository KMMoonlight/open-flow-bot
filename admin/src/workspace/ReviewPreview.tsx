import { getLocale, tr } from "@/i18n";
import { FileMarkdown, FilePreview } from "./FileCheck";
import { useMemo, useState } from "react";
import { Download, GitCompare, FileText, Maximize2 } from "lucide-react";
import { api, downloadFile, errorMessage } from "@/api";
import type { ReviewFile } from "@/api-types/ReviewFile";
import type { ReviewText } from "@/api-types/ReviewText";
import { Button, ErrorBanner, Modal } from "@/components/ui";
import { useAsync } from "@/hooks";
import { csvPreview, reasonNames } from "./reviewText";
import { cellName, sourceLines, lineRange } from "./reviewTargets";

function Contents({ file, data, diff, revise }: { file: ReviewFile; data: ReviewText; diff: boolean; revise?: (mark:string)=>void }) {
  const [cell,setCell] = useState("");
  const [range,setRange] = useState<{start:number;end:number;old:boolean} | null>(null);
  const lines = useMemo(()=>sourceLines(data.text ?? "",diff),[data.text,diff]);
  if (data.binary) return <p className="ws-review-notice">{tr("二进制文件，可下载查看。")}</p>;
  if (!data.text) return <p className="ws-review-notice">{diff ? tr("两个版本的内容相同") : tr("空文件")}</p>;
  const table = !diff && !data.truncated && /\.csv$/i.test(file.path) ? csvPreview(data.text) : null;
  const mark = cell || (range ? lineRange(range.start,range.end,range.old) : "");
  const feedback = revise && mark && <div className="ws-location">
    <span>{tr("已选 · {0}", mark)}</span><button type="button" onClick={()=>revise(mark)}>{tr("针对所选内容修改")}</button>
  </div>;
  if (table) return <>
    <div className="ws-csv-count"><strong>{tr("{0} 条数据", table.count.toLocaleString(getLocale()))}</strong>
      <span>{tr("首行为表头")}{table.count > table.rows.length && tr(" · 展示前 {0} 条", table.rows.length)}</span>
    </div>
    <div className="ws-review-content" tabIndex={0}>
      <table aria-label={file.path}>
        <thead><tr>{table.header.map((cell, i) => <th scope="col" key={i}>{cell}</th>)}</tr></thead>
        <tbody>{table.rows.map((row, i) => <tr key={i}>{row.map((value, j) => {
          const name = cellName(i,j);
          return <td key={j}>{revise ? <button type="button" aria-label={name+" "+value} className="ws-cell"
            aria-pressed={cell===name} onClick={()=>setCell(cell===name?"":name)}>{value}</button> : value}</td>;
        })}</tr>)}</tbody>
      </table>
    </div>
    {feedback}
  </>;
  const limit = 2400;
  const select = (start:number,old:boolean,extend:boolean) => {
    setRange(prev => {
      if (extend && prev && prev.old === old) return { ...prev, end:start };
      return prev?.start === start && prev.end === start && prev.old === old ? null : { start,end:start,old };
    });
  };
  const selection = (root:HTMLElement) => {
    const sel = window.getSelection();
    if (!revise || !sel || sel.isCollapsed || !root.contains(sel.anchorNode) || !root.contains(sel.focusNode)) return;
    const row = (node:Node|null) => node?.parentElement?.closest<HTMLElement>("[data-source-line]")?.dataset;
    const a = row(sel.anchorNode), b = row(sel.focusNode);
    if (a && b && a.old===b.old && Number(a.sourceLine)>0 && Number(b.sourceLine)>0) {
      setRange({ start:Number(a.sourceLine), end:Number(b.sourceLine), old:a.old==="true" });
    }
  };
  const added=lines.filter(l=>l.kind==="+").length, removed=lines.filter(l=>l.kind==="-").length;
  return <>
    {(data.truncated || lines.length > limit) && <p className="ws-review-notice">{tr("正在展示部分内容")}</p>}
    {diff && (added>0 || removed>0) && <div className="ws-line-count">{data.truncated && tr("当前片段 · ")}{tr("新增 {0} 行 · 删除 {1} 行", added, removed)}</div>}
    <pre className="ws-review-content" tabIndex={0} onMouseUp={e=>selection(e.currentTarget)}
      onKeyUp={e=>selection(e.currentTarget)}>{diff || revise ? lines.slice(0, limit).map(({line,number,kind,old}, i) => {
        const selected=!!range && range.old===old && number>=Math.min(range.start,range.end) && number<=Math.max(range.start,range.end);
        return <span key={i} data-line={kind} data-source-line={number} data-old={old} data-selected={selected}>
          {revise && number>0 && <button type="button" className="ws-line-number" aria-label={tr("选择{0}", lineRange(number,number,old))}
            aria-pressed={selected} onClick={e=>select(number,old,e.shiftKey)} data-number={number}/>}{line + "\n"}</span>;
      }) : data.text}</pre>
    {feedback}
  </>;
}

export function ReviewPreview({ turn, ...props }: {
  turn: string; file: ReviewFile; base: string; token: string; refresh: () => void;
  revise?: (mark:string, sha256?:string)=>void; initialDiff?: boolean; compact?: boolean; markdown?: boolean;
}) {
  const { file, revise, compact, initialDiff } = props;
  const contents = <ReviewContents {...props}/>;
  if (!file.can_download || initialDiff) return contents;
  return <FilePreview name={file.path} source={{ kind:"turn", id:turn, key:file.key, sha256:null }}
    revise={revise} compact={compact}>{contents}</FilePreview>;
}

function ReviewContents({ file, base, token, refresh, revise, initialDiff = false, compact = false, markdown }: {
  file: ReviewFile; base: string; token: string; refresh: () => void;
  revise?: (mark:string)=>void; initialDiff?: boolean; compact?: boolean; markdown?: boolean;
}) {
  const [compare, setCompare] = useState(initialDiff || (!file.can_preview && file.can_diff));
  const [fullscreen, setFullscreen] = useState(false);
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const path = base + "/files/" + encodeURIComponent(file.key);
  const diff = compare && file.can_diff;
  const display = diff || file.can_preview;
  const content = useAsync(signal => display
    ? api.get<ReviewText>(path, token, { diff }, signal) : Promise.resolve(null),
  [path, token, diff, display]);

  async function download() {
    setPending(true);
    setProblem(null);
    try {
      await downloadFile(path + "/download", token, file.path.split("/").pop() || "result");
    } catch (error) {
      setProblem(errorMessage(error));
      refresh();
    } finally {
      setPending(false);
    }
  }
  return <section className="ws-review-preview" aria-label={tr("文件内容")}>
    {!compact && <div className="ws-file-header">
      <div className="ws-file-heading"><strong>{file.path}</strong>
        <span>{file.size !== null ? file.size.toLocaleString(getLocale()) + tr(" 字节") : null}</span>
      </div>
      {(display || file.can_download) && <div className="ws-file-toolbar">
        <button type="button" aria-pressed={!diff && display} disabled={!file.can_preview} onClick={() => setCompare(false)}>
          <FileText size={16} strokeWidth={1.5} />{tr("预览")}</button>
        <button type="button" aria-pressed={diff} disabled={!file.can_diff} onClick={() => setCompare(true)}>
          <GitCompare size={16} strokeWidth={1.5} />{tr("查看差异")}</button>
        {display && content.data && !content.data.binary && (
          <button type="button" className="ws-file-full-btn" aria-label={tr("全屏查看")} title={tr("全屏查看")} onClick={() => setFullscreen(true)}>
            <Maximize2 size={16} strokeWidth={1.5} /><span>{tr("全屏查看")}</span>
          </button>
        )}
        <Button type="button" variant="ghost" size="sm" icon={Download} loading={pending} disabled={!file.can_download}
          className="ws-file-dl-btn" aria-label={tr("下载")} title={tr("下载")} onClick={() => void download()}><span>{tr("下载")}</span></Button>
      </div>}
    </div>}
    {compact && initialDiff && !diff && display && <p className="ws-review-notice">{tr("这一版可查看文件内容")}</p>}
    {problem && <ErrorBanner message={problem} />}
    {content.error && <ErrorBanner message={content.error} onRetry={() => { refresh(); content.reload(); }} />}
    {!display && <p className="ws-review-notice">{file.reason && reasonNames[file.reason] || tr("已保存文件信息")}</p>}
    {display && content.loading && !content.data && <p role="status" className="ws-review-notice">{tr("正在读取文件…")}</p>}
    {display && content.data && (markdown && !diff && !content.data.binary && content.data.text ? <>
      {content.data.truncated && <p className="ws-review-notice">{tr("正在展示部分内容")}</p>}
      <FileMarkdown text={content.data.text} />
    </> : <Contents key={String(diff)} file={file} data={content.data} diff={diff} revise={revise} />)}
    <Modal open={fullscreen} onClose={() => setFullscreen(false)} title={file.path} width="max-w-5xl">
      {display && content.data && <Contents key={`full-${String(diff)}`} file={file} data={content.data} diff={diff} revise={revise} />}
    </Modal>
  </section>;
}
