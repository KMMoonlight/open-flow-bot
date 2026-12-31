import { useState } from "react";
import { ChevronDown, ChevronUp, ListTree, Loader2 } from "lucide-react";
import type { Turn } from "@/types";
import type { ProgressFacts } from "./taskProgress";
import "./chatProgress.css";

export function ProgressSummary({ facts, showCurrent = true }: { facts: ProgressFacts; showCurrent?: boolean }) {
  return <dl className="ws-progress-facts">
    {facts.completed && <><dt>已完成</dt><dd>{facts.completed}</dd></>}
    {showCurrent && <><dt>当前</dt><dd>{facts.current}</dd></>}
    {facts.next && <><dt>下一步</dt><dd>{facts.next}</dd></>}
  </dl>;
}

type Props = {
  facts: ProgressFacts; turn: Turn;
  cancelling: boolean; resuming: boolean; pending: boolean; showSide: boolean;
  openDetail?: () => void; inspect: () => void;
};

export function ChatProgress({ facts, turn, openDetail, cancelling, resuming, pending, showSide, inspect }: Props) {
  const [expanded, setExpanded] = useState(false);
  const { status, can_resume } = turn;
  const waiting = status === "waiting_approval";
  const ended = ["failed", "cancelled", "interrupted"].includes(status);
  const paused = status === "paused";
  const onHold = paused || waiting;
  const current = cancelling ? "正在停止…" : resuming ? "正在恢复…" : facts.current;
  const showSummary = expanded && !showSide;
  const showState = !waiting && !showSide &&
    (!facts.streaming || turn.pause_requested || cancelling || resuming);
  const Chevron = expanded ? ChevronUp : ChevronDown;
  if (ended) {
    const reason = status === "cancelled" && pending ? "" : current;
    return <section className="ws-turn-progress is-ended" aria-label="本次进度"
      data-turn-id={turn.id} data-read-turn={turn.id}>
      {reason && <div role="status" className="ws-turn-ended" title={status === "failed" && turn.error !== reason ? turn.error ?? undefined : undefined}>{reason}</div>}
      {facts.uncertain && <button className="ws-check-operation" type="button" onClick={inspect}>
        {facts.receipt}
      </button>}
    </section>;
  }
  return <section className="ws-turn-progress" aria-label="本次进度" data-turn-id={turn.id}>
    <div className="ws-progress-row">
      {showState && <div className="ws-progress-line" role="status">
        {!onHold && <Loader2 size={16} strokeWidth={1.5} className="animate-spin"/>}
        <span title={current}>{current}</span>
      </div>}
      {paused && !can_resume && facts.effects && <button type="button" className="ws-progress-button"
        onClick={inspect}>核对操作</button>}
      {!waiting && !showSide && <button className="ws-progress-button" type="button"
        aria-expanded={expanded} onClick={()=>setExpanded(!expanded)}>详情<Chevron size={16} strokeWidth={1.5} aria-hidden="true"/></button>}
      {openDetail && !waiting && <button type="button" className="ws-progress-button" aria-label="执行详情"
        title="执行详情" onClick={openDetail}><ListTree size={16} strokeWidth={1.5}/></button>}
    </div>
    {showSummary && <ProgressSummary facts={facts} showCurrent={!showState}/>}
    {paused && !can_resume && !showSummary && <p className="ws-hold-note">{facts.next}</p>}
  </section>;
}
