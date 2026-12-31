import { Link } from "react-router-dom";
import { ArrowUpRight, ChevronLeft, ChevronRight, ListChecks } from "lucide-react";
import { formatDate } from "@/api";
import type { DecisionItem } from "@/api-types/DecisionItem";
import type { DecisionPage } from "@/api-types/DecisionPage";
import { Button } from "@/components/ui";
import { useApprovalClock } from "./useProgressRefresh";
import { toolName } from "./executionText";

const actions: Record<string, [string, string, string]> = {
  question: ["补充信息", "回答后继续这次工作", "去回答"],
  approval: ["操作授权", "核对操作对象和范围，选择允许一次或拒绝", "去确认"],
  signoff: ["待验收", "通过这版或提出修改", "查看交付"],
  browser: ["浏览器接管", "在原页面完成操作，再交回助手", "回到对话"],
  resume: ["进度已保存", "可从中断位置继续本次回复", "查看进度"],
  queue: ["待发消息", "核对后续消息，再决定继续或调整", "查看待发"],
  board_review: ["任务板 · 待验收", "核对最终版本，通过交付或提出修改", "查看交付"],
  board_approval: ["任务板 · 写入授权", "核对负责人、目标文件和本次写入", "核对写入"],
  board_budget: ["任务板 · 预算", "调整任务预算或结束本次任务", "查看预算"],
  board_resume: ["任务板 · 待继续", "核对已保存的分工和用量后继续", "查看任务"],
  share_review: ["同事请你复核", "查看指定版本和待核对项", "去复核"],
  share_take: ["同事请你接手", "核对目标、引用和当前结果", "查看交接"],
  share_changes: ["同事提出了修改", "查看意见和对应段落", "去修改"],
  project_run: ["协作项目 · 待执行", "核对指令版本，决定开始执行或撤回", "查看指令"],
  project_delivery: ["协作项目 · 发送申请", "核对这版正文与模拟接收群", "核对申请"],
  project_send: ["协作项目 · 已确认", "在本设备继续发送或撤回", "查看发送"],
  document_send: ["文档 · 已确认", "在本设备继续写入或取消", "查看文档"],
  document_receipt: ["文档 · 待核对", "读回文档并核对这次写入", "核对回执"],
  report_send: ["周报 · 已确认", "在本设备继续投递或取消", "查看周报"],
  report_receipt: ["周报 · 待核对", "查询这次投递的回执", "核对回执"],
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
  if (row.kind.startsWith("document_")) return "/files/deliveries?draft=" + id;
  if (row.kind.startsWith("report_")) return "/jobs/reports?draft=" + id;
  const chat = "/conversations/" + parent;
  switch (row.kind) {
    case "approval":
    case "question": return `${chat}?turn=${item}&approval=${id}`;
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
    <div className="ws-exec-list">{rows.map(row => {
      const [kind, detail, verb] = actions[row.kind] ?? ["待我处理", "查看当前进度", "打开"];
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
          <h3>{row.title || kind}</h3>
          <div className="ws-exec-action">{detail}</div>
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
