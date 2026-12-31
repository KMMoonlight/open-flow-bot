import { useRef, useState } from "react";
import { Link } from "react-router-dom";
import { ArrowRight, ChevronDown, History } from "lucide-react";
import { api, errorMessage } from "@/api";
import type { InstructionPage } from "@/api-types/InstructionPage";
import type { TurnInstruction } from "@/api-types/TurnInstruction";
import { Button, ErrorBanner, useToast } from "@/components/ui";
import { invalidate, useAsync } from "@/hooks";
import type { ConversationQueue } from "./useConversationQueue";
import { useProgressRefresh } from "./useProgressRefresh";

const reasons: Record<string, string> = {
  completed: "任务已完成", cancelled: "任务已停止", interrupted: "任务已中断",
  failed: "任务执行失败", context_limit: "本次上下文已满", permission: "会话权限已变更",
  disabled: "补充本轮已关闭", no_ack: "模型回执待确认，可在对话里查看结果",
};
const forwards: Record<string, string> = { queued: "已转入待发列表", dispatched: "已作为新任务发出", withdrawn: "转入后已撤回" };

export function instructionStatus(item: Pick<TurnInstruction, "status">) {
  switch (item.status) {
    case "pending": return "待加入";
    case "sending": return "等待模型回执";
    case "applied": return "本轮已接收";
    case "not_applied": return "已保留，待安排";
    default: return "送达待确认";
  }
}

function time(value: string) {
  return new Date(value).toLocaleString("zh-CN", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function InstructionPanel({ token, id, active, queue, append, refresh, latestTurn, completed, showTasks, sendRetained }: {
  token: string; id: string; active: boolean; queue: ConversationQueue;
  latestTurn?: string; completed?: boolean; showTasks?: boolean;
  append: (text: string) => void; refresh: () => void;
  sendRetained?: (item: TurnInstruction) => void;
}) {
  const toast = useToast();
  const [expanded, setExpanded] = useState(false);
  const [forward, setForward] = useState<TurnInstruction | null>(null);
  const [before, setBefore] = useState<number | null>(null);
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const locked = useRef(false);
  const url = `/v1/conversations/${id}/instructions`;
  const recent = useAsync(signal => api.get<InstructionPage>(url, token, undefined, signal), [url, token], "instructions");
  const history = useAsync(signal => before === null ? Promise.resolve(null) :
    api.get<InstructionPage>(url, token, { before_seq: before }, signal), [url, token, before], "instructions");
  const latest = recent.data?.items.at(-1);
  const current = before === null ? recent : history;
  useProgressRefresh(recent.reload, recent.loading, active || latest?.status === "pending" || latest?.status === "sending" ? 4500 : 15000);

  function close() {
    setExpanded(false);
    setForward(null);
    setProblem(null);
    setBefore(null);
  }
  async function enqueue() {
    if (!forward || locked.current || !queue.data?.enabled) return;
    locked.current = true;
    setSaving(true);
    setProblem(null);
    try {
      const result = await queue.add({ text: forward.text, client_msg_id: "instruction-" + forward.id, attachments: [] });
      toast.push(result.receipt?.withdrawn ? "这条消息已撤回" :
        result.receipt?.turn_id ? "已作为新任务发出" : "已转入待发列表");
      close();
      refresh();
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      locked.current = false;
      setSaving(false);
      invalidate("instructions");
    }
  }
  if (!latest && !recent.error) return null;
  const retained = !expanded && !recent.error && latest?.status === "not_applied" &&
    latest.text && !latest.forward_status && latest.turn_id === latestTurn && sendRetained;
  const done = latest?.status === "applied" &&
    (latest.turn_status === "completed" || completed && latest.turn_id === latestTurn);
  return <div className="ws-instructions">
    <button className="ws-receipt-link" type="button" aria-expanded={expanded} disabled={saving}
      onClick={() => { if (expanded) close(); else { setExpanded(true); recent.reload(); } }}>
      <History size={16} strokeWidth={1.5} />补充记录<span role="status">{recent.error ? "点击重新同步" :
        latest && (forwards[latest.forward_status ?? ""] ?? (done
          ? latest.turn_id === latestTurn ? "本轮已完成" : "原任务已完成"
          : instructionStatus(latest)))}</span><ChevronDown size={16} strokeWidth={1.5} />
    </button>
    {retained && <div className="ws-unsent ws-draft-action">
      <span title={latest.text}>{latest.text}</span>
      <button type="button" onClick={() => sendRetained(latest)}>
        {active || queue.data?.items.length ? "排到下一项" : "作为新消息发送"}
      </button>
    </div>}
    {expanded && <div className="ws-receipts" role="region" aria-label="补充记录">
      {problem && <ErrorBanner message={problem} />}
      {current.error && <ErrorBanner message={current.error} onRetry={current.reload} />}
      {forward ? <section>
        <strong>作为新任务排到队尾？</strong>
        <p className="ws-receipt-text">{forward.text}</p>
        {forward.status === "unconfirmed" && <p>上次送达情况待确认，转入后将再发送一次。</p>}
        <div className="ws-receipt-actions">
          <Button disabled={saving} onClick={() => { setForward(null); setProblem(null); }}>取消</Button>
          <Button variant="primary" loading={saving} disabled={queue.saving || !queue.data?.enabled} onClick={enqueue}>确认转入队列</Button>
        </div>
      </section> : <>
        {!current.data && current.loading && <p role="status">正在读取记录…</p>}
        {current.data?.items.slice().reverse().map(item => {
          const reusable = item.text && ["not_applied", "unconfirmed"].includes(item.status);
          return <section key={item.id}>
            <div className="ws-receipt-title">
              <strong data-status={item.status}>{instructionStatus(item)}</strong>
              {item.target_step && <span>第 {item.target_step} 步</span>}
              <time>{time(item.created_at)}</time>
            </div>
            <p className="ws-receipt-text">{item.text || "原消息已删除"}</p>
            {item.applied_at && <div className="ws-receipt-meta">加入于 <time dateTime={item.applied_at}>{time(item.applied_at)}</time></div>}
            {item.reason && <div>{reasons[item.reason] || "可在对话中查看任务结果"}</div>}
            {item.forward_status && <div>{forwards[item.forward_status]}</div>}
            {showTasks && latestTurn && latestTurn !== item.turn_id &&
              <Link className="ws-receipt-task" to={`/conversations/${encodeURIComponent(id)}?turn=${encodeURIComponent(item.turn_id)}`}
                onClick={close}>查看对应任务<ArrowRight size={16} strokeWidth={1.5} /></Link>}
            {reusable && <div className="ws-receipt-actions">
              <Button onClick={() => { append(item.text); close(); }}>填入输入框</Button>
              {queue.data?.enabled && !item.forward_status && <Button icon={ArrowRight} disabled={queue.saving} onClick={() => setForward(item)}>转为下一条</Button>}
            </div>}
          </section>;
        })}
        <div className="ws-receipt-actions">
          {before && <Button onClick={() => setBefore(null)}>最新记录</Button>}
          {current.data?.next_before_seq && <Button onClick={() => setBefore(current.data!.next_before_seq)}>更早记录</Button>}
        </div>
      </>}
    </div>}
  </div>;
}
