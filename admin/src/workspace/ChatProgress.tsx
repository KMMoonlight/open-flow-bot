import { tr } from "@/i18n";
import type { Turn } from "@/types";
import type { ProgressFacts } from "./taskProgress";
import { RunIndicator } from "./RunIndicator";
import "./chatProgress.css";

type Props = {
  facts: ProgressFacts; turn: Turn;
  cancelling: boolean; resuming: boolean; pending: boolean; showSide: boolean;
  inspect: () => void;
};

export function ChatProgress({ facts, turn, cancelling, resuming, pending, showSide, inspect }: Props) {
  const { status, can_resume } = turn;
  const ended = ["failed", "cancelled", "interrupted"].includes(status);
  const paused = status === "paused";
  const current = cancelling ? tr("正在停止…") : resuming ? tr("正在恢复…") : facts.current;
  if (ended) {
    const reason = status === "cancelled" && pending ? "" : current;
    return <section className="ws-turn-progress is-ended" aria-label={tr("本次进度")}
      data-turn-id={turn.id} data-read-turn={turn.id}>
      {reason && <div role="status" className="ws-turn-ended" title={status === "failed" && turn.error !== reason ? turn.error ?? undefined : undefined}>{reason}</div>}
      {facts.uncertain && <button className="ws-check-operation" type="button" onClick={inspect}>
        {facts.receipt}
      </button>}
    </section>;
  }
  if (status === "waiting_approval" || showSide) return null;
  if (facts.streaming && !turn.pause_requested && !cancelling && !resuming) return <RunIndicator label={current} />;
  return <section className="ws-turn-progress" aria-label={tr("本次进度")} data-turn-id={turn.id}>
    <div className="ws-progress-row">
      <div className="ws-progress-line" role="status">
        {!paused && <RunIndicator size={24} />}
        <span title={current}>{current}</span>
      </div>
      {paused && !can_resume && facts.effects && <button type="button" className="ws-progress-button"
        onClick={inspect}>{tr("核对操作")}</button>}
    </div>
    {paused && !can_resume && <p className="ws-hold-note">{tr("查看已有步骤，停止后可重新安排")}</p>}
  </section>;
}
