import { getLocale, localizedLabels, tr } from "@/i18n";
import { useState } from "react";
import { Link } from "react-router-dom";
import { ArrowRight, CornerDownRight, ListEnd, X } from "lucide-react";
import { api } from "@/api";
import type { InstructionPage } from "@/api-types/InstructionPage";
import type { TurnInstruction } from "@/api-types/TurnInstruction";
import { Button, ErrorBanner, Modal } from "@/components/ui";
import { useAsync } from "@/hooks";
import { useProgressRefresh } from "./useProgressRefresh";

const reasons: Record<string, string> = localizedLabels({
  cancelled: "任务已停止", interrupted: "任务已中断",
  failed: "任务执行失败", context_limit: "本次上下文已满", permission: "会话权限已变更",
  disabled: "补充本轮已关闭",
});
const forwards: Record<string, string> = localizedLabels({ queued: "待发", dispatched: "已发送", withdrawn: "已撤回" });

export function instructionStatus(item: Pick<TurnInstruction, "status">) {
  switch (item.status) {
    case "pending": return tr("待加入");
    case "sending": return tr("等待模型回执");
    case "applied": return tr("本轮已接收");
    case "not_applied": return tr("未加入本轮");
    default: return tr("送达状态未知");
  }
}

function time(value: string) {
  return new Date(value).toLocaleString(getLocale(), { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function useInstructionRecords(id: string, token: string, enabled: boolean, active: boolean) {
  const url = `/v1/conversations/${id}/instructions`;
  const recent = useAsync(signal => enabled ? api.get<InstructionPage>(url, token, undefined, signal) :
    Promise.resolve(null), [url, token, enabled], "instructions");
  const latest = recent.data?.items.at(-1);
  useProgressRefresh(recent.reload, recent.loading, !enabled ? 0 :
    active || latest?.status === "pending" || latest?.status === "sending" ? 4500 : 15000);
  const hasIssue = !!recent.error || recent.data?.has_older_issues || recent.data?.items.some(item =>
    item.status === "not_applied" || item.status === "unconfirmed");
  return { id, url, recent, hasIssue };
}

export function InstructionPanel({ token, records, active, append, latestTurn, open, setOpen, showTasks, sendRetained }: {
  token: string; records: ReturnType<typeof useInstructionRecords>; active: boolean;
  latestTurn?: string; open: boolean; setOpen: (open: boolean) => void; showTasks?: boolean;
  append: (text: string) => void;
  sendRetained?: (item: TurnInstruction) => void;
}) {
  const [hidden, setHidden] = useState<string[]>([]);
  const [before, setBefore] = useState<number | null>(null);
  const { id, url, recent } = records;
  const history = useAsync(signal => before === null ? Promise.resolve(null) :
    api.get<InstructionPage>(url, token, { before_seq: before }, signal), [url, token, before], "instructions");
  const current = before === null ? recent : history;

  function close() {
    setOpen(false);
    setBefore(null);
  }
  const outstanding = recent.data?.items.filter(item =>
    item.turn_id === latestTurn && item.text && !item.forward_status && !hidden.includes(item.id) &&
    (item.status === "not_applied" || item.status === "unconfirmed" || (active && item.status === "pending"))
  ) ?? [];
  function collect(item: TurnInstruction) {
    append(item.text);
    setHidden(previous => [...previous, item.id]);
    close();
    requestAnimationFrame(() => document.querySelector<HTMLTextAreaElement>(".ws-composer-row textarea")?.focus());
  }
  function send(item: TurnInstruction) {
    if (!sendRetained || item.forward_status) return;
    close();
    sendRetained(item);
  }
  return <>
    {outstanding.length > 0 && <section className="ws-queue ws-instructions" aria-label={tr("待处理补充")}>
      <ul className="ws-queue-list">
        {outstanding.map(item => <li key={item.id} className="ws-queue-row">
          <ListEnd className="ws-queue-icon" size={14} strokeWidth={1.5} aria-hidden />
          {item.status === "pending" ? <>
            <span className="ws-queue-content" title={item.text}>{item.text}</span>
            <span role="status">{tr("待加入")}</span>
          </> : <>
            <button type="button" className="ws-queue-content" title={item.text} aria-label={tr("编辑补充 {0}", item.text)}
              onClick={() => collect(item)}>{item.text}</button>
            <button className="ws-queue-guide" type="button" disabled={!sendRetained} onClick={() => send(item)}>
              <CornerDownRight size={15} />{item.status === "unconfirmed" ? tr("重发") : tr("发送")}
            </button>
            <button type="button" aria-label={tr("收起这条补充")} title={tr("收起")} onClick={() => setHidden(previous => [...previous, item.id])}><X size={16} /></button>
          </>}
        </li>)}
      </ul>
    </section>}
    <Modal open={open} onClose={close} title={tr("补充记录")}>
      <div className="ws-receipts">
        {!current.loading && !current.error && !current.data?.items.length && <p>{tr("暂无补充记录")}</p>}
        {current.error && <ErrorBanner message={current.error} onRetry={current.reload} />}
        {!current.data && current.loading && <p role="status">{tr("正在读取记录…")}</p>}
        {current.data?.items.slice().reverse().map(item => {
          const reusable = item.text && !item.forward_status && ["not_applied", "unconfirmed"].includes(item.status);
          const reason = !item.forward_status && item.reason && reasons[item.reason];
          return <section key={item.id}>
            <div className="ws-receipt-title">
              <strong data-status={item.forward_status ?? item.status}>{item.forward_status ? forwards[item.forward_status] : instructionStatus(item)}</strong>
              {item.target_step && <span>{tr("第 {0} 步", item.target_step)}</span>}
              <time>{time(item.created_at)}</time>
            </div>
            <p className="ws-receipt-text">{item.text || tr("原消息已删除")}</p>
            {item.applied_at && <div className="ws-receipt-meta">{tr("加入于 ")}<time dateTime={item.applied_at}>{time(item.applied_at)}</time></div>}
            {reason && <div>{reason}</div>}
            {showTasks && latestTurn && latestTurn !== item.turn_id &&
              <Link className="ws-receipt-task" to={`/conversations/${encodeURIComponent(id)}?turn=${encodeURIComponent(item.turn_id)}`}
                onClick={close}>{tr("查看对应任务")}<ArrowRight size={16} strokeWidth={1.5} /></Link>}
            {reusable && <div className="ws-receipt-actions">
              <Button onClick={() => collect(item)}>{tr("编辑")}</Button>
              {sendRetained && <Button onClick={() => send(item)}>{item.status === "unconfirmed" ? tr("重发") : tr("发送")}</Button>}
            </div>}
          </section>;
        })}
        <div className="ws-receipt-actions">
          {before && <Button onClick={() => setBefore(null)}>{tr("最新记录")}</Button>}
          {current.data?.next_before_seq && <Button onClick={() => setBefore(current.data!.next_before_seq)}>{tr("更早记录")}</Button>}
        </div>
      </div>
    </Modal>
  </>;
}
