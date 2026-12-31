import { useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ChevronLeft, ChevronRight, Download, FileCheck2 } from "lucide-react";
import { useAuth } from "@/auth";
import { api, downloadFile, formatBytes } from "@/api";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Select } from "@/components/ui";
import type { CheckFile } from "@/api-types/CheckFile";
import type { DocumentCheck } from "@/api-types/DocumentCheck";
import { useAction } from "./useAction";

export const checkable = (name: string) => /\.(csv|xlsx|md|docx|pptx|pdf|html?)$/i.test(name);
export const checkLink = (id: string,hash?: string) => "/files?preview="+encodeURIComponent(id)+(hash?"&sha="+encodeURIComponent(hash):"");
const positions = ["左上","上方","右上","左侧","中间","右侧","左下","下方","右下"];
const isolated = '<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src \'none\'; style-src \'unsafe-inline\'; form-action \'none\'; base-uri \'none\'"><style>:root{color-scheme:light dark}body{font:15px/1.6 system-ui;color:CanvasText;background:Canvas;margin:16px;overflow-wrap:anywhere}table{border-collapse:collapse}td,th{padding:6px;border:1px solid color-mix(in srgb,CanvasText 18%,transparent)}summary{cursor:pointer;color:LinkText}svg{max-width:100%}</style>';

type Revision = (location: string, sha256: string) => void;
function Display({ data,source,revise,compact }: { data: DocumentCheck; source: CheckFile; revise?: Revision; compact?: boolean }) {
  const { token } = useAuth();
  const { run,error,busy } = useAction();
  const [index,setIndex] = useState(0);
  const [location,setLocation] = useState("");
  const [sheet,setSheet] = useState(0);
  const { output: o } = data;
  const table = o.tables[sheet];
  const page = o.pages[index];
  const go = (i: number) => { setIndex(i); setLocation(""); };
  const download = () => run(() => {
    const query = new URLSearchParams({ kind: source.kind,id: source.id,sha256:data.sha256 });
    if (source.key) query.set("key",source.key);
    return downloadFile("/v1/file-checks/download?"+query,token!,data.name);
  });
  const mark = location || (page ? "第 "+page.number+" 页" : table ? "工作表 "+table.name : "全文");
  return <article className="up-card up-inspector">
    <header className="up-row up-spread">
      <div className="up-grow">{!compact && <h2>{data.name}</h2>}
        <small title={`SHA-256 ${data.sha256}`}>{compact ? `${data.format.toUpperCase()} 预览` :
          formatBytes(data.size)}</small></div>
      {data.state!=="checked" && <span className="up-tag" data-state="changes">待核对</span>}
      {!compact && <Button type="button" icon={Download} loading={busy} onClick={download}>下载此版</Button>}
    </header>
    {error && <ErrorBanner message={error} />}
    {o.findings.map(f=><p key={f}>{f}</p>)}
    {table && <>
      <div className="up-row">
        {o.tables.length>1 ? <Select className="up-grow" aria-label="工作表" value={sheet} onChange={e=>{setSheet(+e.target.value);setLocation("");}}>
          {o.tables.map((t,i)=><option key={i} value={i}>{t.name}</option>)}</Select> : <strong>{table.name}</strong>}
        <small>{table.count} 条数据 · {table.types.length} 列{table.formulas>0 && " · "+table.formulas+" 个公式"} {table.count>100 && " · 预览前 100 条"}</small>
      </div>
      <div className="up-sheet" tabIndex={0} role="region" aria-label="表格预览">
        <table><thead><tr>{table.rows[0]?.map((v,i)=><th key={i}>{v}<small>{table.types[i]}</small></th>)}</tr></thead>
          <tbody>{table.rows.slice(1).map((r,i)=><tr key={i}>
            {r.map((v,j)=>{
              const cell = table.name+" 第 "+(i+2)+" 行，第 "+(j+1)+" 列";
              return <td key={j}>{revise ? <button type="button" aria-pressed={location===cell} aria-label={cell} onClick={()=>setLocation(cell)}>{v}</button> : v}</td>;
            })}
          </tr>)}</tbody>
          <tfoot><tr>{table.totals.map((v,i)=><td key={i}>{v && "合计 "+v}</td>)}</tr></tfoot>
        </table>
      </div>
    </>}
    {page && <>
      {o.pages.length>1 && <div className="up-row up-spread">
        <Button type="button" icon={ChevronLeft} disabled={!index} onClick={()=>go(index-1)}>上一页</Button>
        <strong>第 {page.number} / {o.pages.length} 页</strong>
        <Button type="button" icon={ChevronRight} disabled={index+1>=o.pages.length} onClick={()=>go(index+1)}>下一页</Button>
      </div>}
      {page.findings.map(f=><p key={f} role="status">{f}</p>)}
      <div className="up-paper">
        <img alt={"第 "+page.number+" 页预览"} src={"data:image/jpeg;base64,"+page.image} />
        {revise && <div className="up-regions">{positions.map(part=>{
          const name = "第 "+page.number+" 页"+part;
          return <button key={name} type="button" aria-label={"标记"+name} aria-pressed={location===name} onClick={()=>setLocation(v=>v===name?"":name)} />;
        })}</div>}
      </div>
      {page.text && <details className="up-detail"><summary>本页文字 {page.ocr_confidence!=null && " · OCR "+page.ocr_confidence+"%"}</summary><p className="up-body">{page.text}</p></details>}
    </>}
    {o.text && <div className="transcript-md up-sheet"><ReactMarkdown remarkPlugins={[remarkGfm]}
      components={{img:({alt})=><span>{alt}</span>,a:({children})=><span>{children}</span>}}>{o.text}</ReactMarkdown></div>}
    {o.html && <iframe title="报告预览" sandbox="" referrerPolicy="no-referrer" className="up-frame" srcDoc={isolated+o.html} />}
    {revise && <div className="up-row up-spread"><small>已选 · {mark}</small>
      <Button type="button" onClick={()=>revise(mark,data.sha256)}>针对所选内容修改</Button>
    </div>}
  </article>;
}

export function Inspector({ source,revise,compact }: { source: CheckFile; revise?: Revision; compact?: boolean }) {
  const { token } = useAuth();
  const { data,error,reload } = useAsync(signal=>api.post<DocumentCheck>("/v1/file-checks",token!,source,signal),
    [token,source.kind,source.id,source.key,source.sha256]);
  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!data) return <div role="status" className="up-meta">正在核对内容与文件版本…</div>;
  return <Display key={data.sha256} data={data} source={source} revise={revise} compact={compact}/>;
}
export function InlineCheck({ name,source,revise }: { name: string; source: CheckFile; revise?: Revision }) {
  const { me } = useAuth();
  const [show,setShow] = useState(false);
  if (!me?.capabilities?.includes("file_review") || !checkable(name)) return null;
  return <div className="up-stack">
    <div><button type="button" className="up-link" aria-expanded={show} onClick={()=>setShow(!show)}>
      <FileCheck2 size={16} strokeWidth={1.5}/>{show?"收起检查":"检查文件"}</button></div>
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
  if (!children) return <p role="status">当前账号尚未开启文件检查</p>;
  return <>{children}{allowed && <InlineCheck name={name} source={source} revise={revise}/>}</>;
}
