import { useState } from "react";
import { ChevronDown, ListTree, Loader2 } from "lucide-react";
import { Button } from "@/components/ui";
import type { Turn } from "@/types";
import { ExecutionDialog, type useExecution } from "./ExecutionCard";
import type { ProgressFacts } from "./taskProgress";
import "./chatProgress.css";

export function ProgressSummary({ facts }: { facts: ProgressFacts }) {
  return <dl className="ws-progress-facts">
    {facts.completed && <><dt>已完成</dt><dd>{facts.completed}</dd></>}
    <dt>当前</dt><dd>{facts.current}</dd>
    <dt>下一步</dt><dd>{facts.next}</dd>
  </dl>;
}

type Props = {
  facts: ProgressFacts; turn: Turn; info?: ReturnType<typeof useExecution>;
  cancelling: boolean; resuming: boolean; busy: boolean; pending: boolean; showSide: boolean;
  resume: () => void; restart?: () => void; inspect: () => boolean;
};

export function ChatProgress({ facts, turn, info, cancelling, resuming, busy, pending,
  showSide, resume, restart, inspect }: Props) {
  const [expanded, setExpanded] = useState(false);
  const [detail, setDetail] = useState(false);
  const { status, can_resume } = turn;
  const waiting = status === "waiting_approval";
  const ended = ["failed", "cancelled", "interrupted"].includes(status);
  const paused = status === "paused";
  const onHold = paused || waiting;
  const recovery = status === "interrupted" && can_resume && !facts.uncertain;
  const current = cancelling ? "正在停止…" : resuming ? "正在恢复…" : facts.current;
  const showSummary = expanded && !showSide && !ended;
  const showState = !waiting && !showSummary && !showSide &&
    (!facts.streaming || turn.pause_requested || cancelling || resuming);
  const examine = facts.effects && !recovery && (ended || paused && !can_resume);
  const holdNote = paused && (pending || !can_resume);
  const compact = !ended && !showState && !showSummary && !recovery && !examine && !holdNote;
  return <section className={ended ? "ws-turn-progress is-ended" : compact ? "ws-turn-progress is-compact" : "ws-turn-progress"}
    aria-label="本次进度" data-turn-id={turn.id} data-read-turn={ended ? turn.id : undefined}>
    {ended && <div className="ws-recovery">
      <div role="status" className="ws-turn-ended">
        {status === "failed" ? turn.error || (facts.risk ? "执行失败" : "执行失败，可编辑原消息后重发") :
          status === "cancelled" ? pending ? "" : "已停止生成" :
          recovery ? "回复已中断，继续执行将重新生成本次回复，按实际用量计费" :
            "回复已中断"}
        {facts.completed && <span>已完成 · {facts.completed}</span>}
        {examine && facts.uncertain && <span>{facts.receipt}，确认结果后可补充剩余要求。</span>}
      </div>
    </div>}
    {showSummary && <ProgressSummary facts={facts}/>}
    <div className="ws-progress-row">
      {!ended && showState && <div className="ws-progress-line" role="status">
        {!onHold && <Loader2 size={16} strokeWidth={1.5} className="animate-spin"/>}
        <span title={current}>{current}</span>
      </div>}
      {recovery && <Button size="sm" loading={resuming} disabled={busy} onClick={resume}>继续执行</Button>}
      {examine && <button type="button" className="ws-progress-button" onClick={() => {
        if (!inspect() && info) setDetail(true);
      }}>核对操作</button>}
      {ended && status !== "cancelled" && !recovery && !facts.risk && restart && <>
        <button type="button" className="ws-progress-button" onClick={restart}>编辑原消息</button>
        <small>重新发送会从头开始，按实际用量计费</small>
      </>}
      {!ended && !waiting && !showSide && <button className="ws-progress-button" type="button"
        aria-expanded={expanded} onClick={()=>setExpanded(!expanded)}>进展<ChevronDown size={16} strokeWidth={1.5}/></button>}
      {info && !waiting && <button type="button" className="ws-progress-button" aria-label="执行详情"
        title="执行详情" onClick={() => setDetail(true)}><ListTree size={16} strokeWidth={1.5}/></button>}
    </div>
    {paused && pending && <p className="ws-hold-note">任务已暂停，新消息会先排在后面</p>}
    {paused && !can_resume && <p className="ws-hold-note">{facts.next}</p>}
    {detail && info && <ExecutionDialog info={info} close={()=>setDetail(false)} inChat/>}
  </section>;
}
