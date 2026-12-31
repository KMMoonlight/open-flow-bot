import { animateList } from "@/components/listMotion";
import { Link } from "react-router-dom";
import { ArrowUpRight, ChevronLeft, ChevronRight, ListChecks } from "lucide-react";
import { formatDate } from "@/api";
import type { DecisionItem } from "@/api-types/DecisionItem";
import type { DecisionPage } from "@/api-types/DecisionPage";
import { Button } from "@/components/ui";
import { useApprovalClock } from "./useProgressRefresh";
import { toolName } from "./executionText";
import { conversationApprovalPath } from "./approvalText";

const actions: Record<string, [string, string]> = {
  question: ["补充信息", "去回答"],
  approval: ["操作授权", "去确认"],
  signoff: ["待验收", "查看交付"],
  browser: ["浏览器接管", "回到对话"],
  resume: ["回复中断", "查看进度"],
  queue: ["待发消息", "查看待发"],
  board_review: ["任务板 · 待验收", "查看交付"],
  board_approval: ["任务板 · 写入授权", "核对写入"],
  board_budget: ["任务板 · 预算", "查看预算"],
  board_resume: ["任务板 · 待继续", "查看任务"],
  share_review: ["同事请你复核", "去复核"],
  share_take: ["同事请你接手", "查看交接"],
  share_changes: ["同事提出了修改", "去修改"],
  project_run: ["协作项目 · 待执行", "查看指令"],
  document_send: ["文档 · 已确认", "查看文档"],
  document_receipt: ["文档 · 待核对", "核对回执"],
  report_receipt: ["历史投递 · 待核对", "核对回执"],
};

export function decisionLink(row: DecisionItem) {
  const id = encodeURIComponent(row.id);
  const parent = encodeURIComponent(row.container);
  const item = encodeURIComponent(row.item ?? "");
  if (row.kind.startsWith("board_")&&row.container.startsWith("chat:"))
    return `/conversations/${encodeURIComponent(row.container.slice(5))}?delegation=${id}`;
  if (row.kind.startsWith("board_")) return `/teams/${parent}/boards?board=${id}` + (item ? "&task=" + item : "");
  if (row.kind.startsWith("share_")) return `/projects/${parent}?exchange=${id}`;
  if (row.kind.startsWith("project_")) return `/projects/${parent}?item=${id}`;
  if (row.kind.startsWith("document_") || row.kind === "report_receipt") return "/files/deliveries?draft=" + id;
  const chat = "/conversations/" + parent;
  switch (row.kind) {
    case "approval":
    case "question": return conversationApprovalPath(row.container, row.item ?? "", row.id);
    case "signoff": return `${chat}?turn=${id}&review=1`;
    case "queue": return chat + "?queue=1";
    case "browser": return `${chat}?turn=${id}&browser=1`;
    default: return `${chat}?turn=${id}`;
  }
}

export function DecisionList({ data, offset, move }: { data: DecisionPage; offset: number; move: (value: number) => void }) {
  const { now } = useApprovalClock();
  const rows = data.items.filter(row => !row.expires_at || Date.parse(row.expires_at) > now);
  const total = data.total - (data.items.length - rows.length);
  return <>
    {offset > 0 && <Button icon={ChevronLeft} onClick={() => move(0)}>返回最新记录</Button>}
    {!rows.length ? <div className="ws-exec-empty"><ListChecks size={26} strokeWidth={1.5} />暂无匹配记录</div> :
      <p className="ws-decision-count">共 {total} 项</p>}
    <div ref={animateList} className="ws-exec-list">{rows.map(row => {
      const [kind, verb] = actions[row.kind] ?? ["待我处理", "打开"];
      const approval = row.kind === "approval" || row.kind === "question";
      const repeated = approval && rows.some(other => other.id !== row.id && row.item === other.item && row.tool === other.tool);
      return <article key={JSON.stringify([row.kind,row.id,row.item,row.version])} className="ws-exec-card"
        data-turn-id={approval ? row.item : row.id} data-decision-id={row.id} aria-label={kind}>
        <div className="ws-exec-copy">
          <div className="ws-exec-meta"><span className="ws-exec-status">{kind}</span>
            {row.version && <span>版本 {row.version.slice(0,9)}</span>}
            {row.kind === "approval" && row.tool && <span>{toolName(row.tool)}</span>}
            {repeated && <span>请求 {row.id.slice(-6)}</span>}
            {row.expires_at ?
              <time dateTime={row.expires_at}>{formatDate(row.expires_at)} 到期</time> :
              <time dateTime={row.updated_at}>{formatDate(row.updated_at)}</time>}</div>
          {row.title && row.title !== kind && <h3>{row.title}</h3>}
        </div>
        <div className="ws-exec-actions"><Link className="ws-exec-primary" to={decisionLink(row)}>{verb}<ArrowUpRight size={16} strokeWidth={1.5} /></Link></div>
      </article>;
    })}</div>
    <div className="ws-exec-pages">
      {offset > 0 && <Button icon={ChevronLeft} onClick={()=>move(Math.max(0,offset-30))}>上一页</Button>}
      {data.total > offset + data.items.length && <Button icon={ChevronRight} onClick={()=>move(offset+data.items.length)}>下一页</Button>}
    </div>
  </>;
}
