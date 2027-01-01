import { tr } from "@/i18n";
import { approvalLabel, clarification, questionRecord } from "./approvalText";
import { api } from "@/api";
import type { Approval, Message, MessagesPage, Turn } from "@/types";
import { callsOf } from "./toolHistory";

export async function findEarlierQuestion(token: string, chat: string, turn: string, id: string,
  messages: Message[], hasMore: boolean, signal: AbortSignal) {
  const missing = tr("原提问已移除或访问权限已变化");
  if (![turn, id].every(value => /^[a-zA-Z0-9_-]{1,128}$/.test(value))) throw new Error(missing);
  const action = await api.get<Approval>("/v1/approvals/" + id, token, undefined, signal);
  if (action.turn_id !== turn || action.tool !== "ask_user") throw new Error(missing);
  const task = await api.get<Turn>("/v1/turns/" + turn, token, undefined, signal);
  if (task.conversation_id !== chat) throw new Error(missing);
  const matches = (m: Message) => m.turn_id === turn && m.role === "assistant" &&
    callsOf(m).some(call => call.id === action.tool_call_id);
  let anchor = messages.find(matches);
  let before = messages[0]?.seq;
  const pages: Message[][] = [];
  while (!anchor && hasMore && before > 1) {
    const page = await api.get<MessagesPage>(`/v1/conversations/${chat}/messages`, token,
      { before_seq: before, limit: 200 }, signal);
    if (!page.messages.length || page.first_seq >= before) break;
    pages.push(page.messages);
    anchor = page.messages.find(matches);
    before = page.first_seq;
    hasMore = page.has_more;
  }
  if (!anchor) throw new Error(missing);
  return { action, anchor: anchor.id, older: pages.reverse().flat(), hasMore };
}

export function AnsweredQuestion({ item, status = item.status }: { item: Approval; status?: string }) {
  return <QuestionRecord id={item.id} status={status} action={item.action}
    output={clarification(item.action).questions.length > 1 ? item.answer : { answer: item.answer }} />;
}

export function QuestionRecord({ id, status, action, output }: {
  id: string; status: string; action: unknown; output: unknown;
}) {
  const entries = questionRecord(action, output);
  return <section className="ws-approval-record rounded-xl border border-hairline bg-surface p-3"
    data-approval-id={id} tabIndex={-1} aria-label={tr("提问记录")}>
    <span className="ws-call-state" role="status">{approvalLabel(status, true)}</span>
    {entries.map(({ question, answer }, index) => <div key={index} className="whitespace-pre-wrap">
      <p className="text-sm font-medium text-ink">{question}</p>
      {status === "allowed" && answer && <p className="mt-1 text-ink-muted">{answer}</p>}
    </div>)}
  </section>;
}
