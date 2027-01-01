import { tr } from "@/i18n";
import { useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ChevronLeft, ChevronRight, Download, FileCheck2 } from "lucide-react";
import { useAuth } from "@/auth";
import { api, downloadFile } from "@/api";
import { useDevMode } from "@/devMode";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Select } from "@/components/ui";
import type { CheckFile } from "@/api-types/CheckFile";
import type { DocumentCheck } from "@/api-types/DocumentCheck";
import { useAction } from "./useAction";

export const checkable = (name: string) => /\.(csv|xlsx|md|docx|pptx|pdf|html?)$/i.test(name);
const positions = ["左上","上方","右上","左侧","中间","右侧","左下","下方","右下"] as const;
const isolated = '<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src \'none\'; style-src \'unsafe-inline\'; form-action \'none\'; base-uri \'none\'"><style>:root{color-scheme:light dark}body{font:15px/1.6 system-ui;color:CanvasText;background:Canvas;margin:16px;overflow-wrap:anywhere}table{border-collapse:collapse}td,th{padding:6px;border:1px solid color-mix(in srgb,CanvasText 18%,transparent)}summary{cursor:pointer;color:LinkText}svg{max-width:100%}</style>';

type Revision = (location: string, sha256: string) => void;
export function FileMarkdown({ text }: { text: string }) {
  return <div className="transcript-md ws-file-markdown"><ReactMarkdown remarkPlugins={[remarkGfm]}
    components={{ img: ({ alt }) => <span>{alt}</span>, a: ({ children }) => <span>{children}</span> }}>{text}</ReactMarkdown></div>;
}

function Display({ data,source,revise,compact }: { data: DocumentCheck; source: CheckFile; revise?: Revision; compact?: boolean }) {
  const { token } = useAuth();
  const { devMode } = useDevMode();
  const { run,error,busy } = useAction();
  const [index,setIndex] = useState(0);
  const [location,setLocation] = useState("");
  const [sheet,setSheet] = useState(0);
  const { output: o } = data;
  const table = o.tables[sheet];
  const page = o.pages[index];
  const shown = table ? table.rows.slice(1) : [];
  const go = (i: number) => { setIndex(i); setLocation(""); };
  const download = () => run(() => {
    const query = new URLSearchParams({ kind: source.kind,id: source.id,sha256:data.sha256 });
    if (source.key) query.set("key",source.key);
    return downloadFile("/v1/file-checks/download?"+query,token!,data.name);
  });
  const mark = location || (page ? tr("第 {0} 页", page.number) : table ? tr("工作表 ")+table.name : tr("全文"));
  return <article className="up-card up-inspector">
    {(!compact || data.state !== "checked") && <header className="up-row up-spread">
      {!compact && <h2 className="up-grow">{data.name}</h2>}
      {data.state!=="checked" && <span className="up-tag" data-state="changes">{tr("待核对")}</span>}
      {!compact && <Button type="button" icon={Download} loading={busy} onClick={download}>{tr("下载此版")}</Button>}
    </header>}
    {error && <ErrorBanner message={error} />}
    {o.findings.map(f=><p key={f}>{f}</p>)}
    {table && <>
      {o.tables.length>1 ? <Select aria-label={tr("工作表")} value={sheet} onChange={e=>{setSheet(+e.target.value);setLocation("");}}>
        {o.tables.map((t,i)=><option key={i} value={i}>{t.name}</option>)}</Select> :
        data.format === "xlsx" && <strong>{table.name}</strong>}
      {table.count > shown.length && <p className="up-meta">
        {tr("共 {0} 条，展示前 {1} 条", table.count, shown.length)}
      </p>}
      <div className="up-sheet" tabIndex={0} role="region" aria-label={tr("表格预览")}
        aria-description={tr("{0} 条数据 · {1} 列", table.count, table.types.length)}>
        <table><thead><tr>{table.rows[0]?.map((v,i)=><th scope="col" key={i} title={table.types[i]}>{v}</th>)}</tr></thead>
          <tbody>{shown.map((r,i)=><tr key={i}>
            {r.map((v,j)=>{
              const cell = tr("{0} 第 {1} 行，第 {2} 列", table.name, i+2, j+1);
              return <td key={j}>{revise ? <button type="button" aria-pressed={location===cell} aria-label={cell} onClick={()=>setLocation(cell)}>{v}</button> : v}</td>;
            })}
          </tr>)}</tbody>
          <tfoot><tr>{table.totals.map((v,i)=><td key={i}>{v && tr("合计 ")+v}</td>)}</tr></tfoot>
        </table>
      </div>
    </>}
    {page && <>
      {o.pages.length>1 && <div className="up-row up-spread">
        <Button type="button" icon={ChevronLeft} disabled={!index} onClick={()=>go(index-1)}>{tr("上一页")}</Button>
        <strong>{tr("第 {0} / {1} 页", page.number, o.pages.length)}</strong>
        <Button type="button" icon={ChevronRight} disabled={index+1>=o.pages.length} onClick={()=>go(index+1)}>{tr("下一页")}</Button>
      </div>}
      {page.findings.map(f=><p key={f} role="status">{f}</p>)}
      <div className="up-paper">
        <img alt={tr("第 {0} 页预览", page.number)} src={"data:image/jpeg;base64,"+page.image} />
        {revise && <div className="up-regions">{positions.map(part=>{
          const name = tr("第 {0} 页{1}", page.number, tr(part));
          return <button key={name} type="button" aria-label={tr("标记")+name} aria-pressed={location===name} onClick={()=>setLocation(v=>v===name?"":name)} />;
        })}</div>}
      </div>
      {page.text && <details className="up-detail"><summary>{tr("本页文字 ")}{page.ocr_confidence!=null && " · OCR "+page.ocr_confidence+"%"}</summary><p className="up-body">{page.text}</p></details>}
    </>}
    {o.text && <div className="up-sheet"><FileMarkdown text={o.text} /></div>}
    {o.html && <iframe title={tr("报告预览")} sandbox="" referrerPolicy="no-referrer" className="up-frame" srcDoc={isolated+o.html} />}
    {devMode && <details className="up-detail">
      <summary>{tr("文件信息")}</summary>
      {table && <p>{tr("{0} 条数据 · {1} 列", table.count, table.types.length)}{table.formulas>0 && " · "+table.formulas+tr(" 个公式")}</p>}
      <code className="break-all">SHA-256 {data.sha256}</code>
    </details>}
    {revise && <div className="up-row up-spread"><small>{tr("已选 · {0}", mark)}</small>
      <Button type="button" onClick={()=>revise(mark,data.sha256)}>{tr("针对所选内容修改")}</Button>
    </div>}
  </article>;
}

export function Inspector({ source,revise,compact }: { source: CheckFile; revise?: Revision; compact?: boolean }) {
  const { token } = useAuth();
  const { data,error,reload } = useAsync(signal=>api.post<DocumentCheck>("/v1/file-checks",token!,source,signal),
    [token,source.kind,source.id,source.key,source.sha256]);
  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!data) return <div role="status" className="up-meta">{tr("正在核对内容与文件版本…")}</div>;
  return <Display key={data.sha256} data={data} source={source} revise={revise} compact={compact}/>;
}
export function InlineCheck({ name,source,revise }: { name: string; source: CheckFile; revise?: Revision }) {
  const { me } = useAuth();
  const [show,setShow] = useState(false);
  if (!me?.capabilities?.includes("file_review") || !checkable(name)) return null;
  return <div className="up-stack">
    <div><button type="button" className="up-link" aria-expanded={show} onClick={()=>setShow(!show)}>
      <FileCheck2 size={16} strokeWidth={1.5}/>{show?tr("收起检查"):tr("检查文件")}</button></div>
    {show && <div className="up-page"><Inspector source={source} revise={revise} /></div>}
  </div>;
}

export function FilePreview({ source, name, revise, compact, children }: {
  source: CheckFile; name: string; revise?: Revision; compact?: boolean; children?: React.ReactNode;
}) {
  const { me } = useAuth();
  const allowed = me?.capabilities?.includes("file_review");
  const structured = !children || /\.(docx|pptx|xlsx|pdf|html?)$/i.test(name);
  if (allowed && structured) return <div className="up-page"><Inspector source={source} revise={revise} compact={compact}/></div>;
  if (!children) return <p role="status">{tr("当前账号尚未开启文件检查")}</p>;
  return <>{children}{!compact && allowed && <InlineCheck name={name} source={source} revise={revise}/>}</>;
}
