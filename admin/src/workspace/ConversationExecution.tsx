import { tr } from "@/i18n";
import { useState } from "react";
import { Link } from "react-router-dom";
import { api } from "@/api";
import { Button, ErrorBanner } from "@/components/ui";
import { useAsync } from "@/hooks";
import type { Bot, Message, MessagesPage } from "@/types";
import type { ExecutionSummary } from "@/api-types/ExecutionSummary";
import { ExecutionCard, ExecutionDialog, useExecution } from "./ExecutionCard";
import { MessageView, type ReplyAction } from "./MessageView";
import { toolHistory } from "./toolHistory";

function OriginalMessages({ item, token, bot, onReply }: { item: ExecutionSummary; token: string; bot?: Bot; onReply?: ReplyAction }) {
  const start = item.first_message_seq;
  const [earlier, setEarlier] = useState<Message[]>([]);
  const after = earlier.at(-1)?.seq ?? (start ?? 1) - 1;
  const page = useAsync(signal => start === null ? Promise.resolve(null) :
    api.get<MessagesPage>(`/v1/conversations/${item.conversation_id}/messages`, token,
      { after_seq: after, limit: 100 }, signal), [token, item.conversation_id, start, after]);
  const loaded = page.data?.messages ?? [];
  const matches = loaded.filter(message => message.turn_id === item.id);
  const messages = [...earlier, ...matches];
  const results = toolHistory(messages);
  return <div className="ws-chat-scroll">
    <div className="ws-chat-column ws-message-flow" aria-label={tr("历史任务原消息")} role="region">
      {messages.map(message => <MessageView key={message.id} message={message} results={results} bot={bot} botName={item.bot} token={token} active={false} onReply={onReply} />)}
      {page.loading && <p role="status">{tr("正在定位原消息…")}</p>}
      {page.error && <ErrorBanner message={page.error} onRetry={page.reload} />}
      {!messages.length && !page.loading && !page.error && <p>{tr("已保留任务摘要，可展开查看执行详情。")}</p>}
      {page.data?.has_more && matches.length > 0 && loaded.at(-1)?.turn_id === item.id &&
        <Button onClick={() => setEarlier(messages)}>{tr("继续读取本次消息")}</Button>}
    </div>
  </div>;
}

export function ConversationExecution({ token, id, turn, bot, archive = false, controls, onReply }: {
  bot?: Bot;
  onReply?: ReplyAction;
  token: string; id: string; turn: string; archive?: boolean; controls?: React.ReactNode;
}) {
  const info = useExecution(turn, token, id);
  const [open, setOpen] = useState(false);
  const item = info.data?.summary;
  const pending = () => {
    const target = document.querySelector<HTMLElement>(".ws-pending-action");
    target?.scrollIntoView({ block: "center" });
    target?.querySelector<HTMLElement>("textarea, input, button:enabled")?.focus({ preventScroll: true });
  };
  return <>
    <div className="ws-exec-dock">
      {archive && <nav>
        {item?.status === "completed" ? <button className="ws-exec-more" type="button" onClick={() => setOpen(true)}>{tr("执行详情")}</button> : <span>{tr("历史任务")}</span>}
        <Link to={`/conversations/${id}`} replace>{tr("返回最新对话")}</Link></nav>}
      {info.error && <ErrorBanner message={info.error} onRetry={info.reload} />}
      {archive && !item && info.loading && <p role="status">{tr("正在定位原对话…")}</p>}
      {item && item.status !== "completed" ? <ExecutionCard item={item} expand={() => setOpen(true)} onPending={archive ? undefined : pending} controls={controls} /> : controls}
    </div>
    {archive && item && <OriginalMessages key={item.id} item={item} token={token} bot={bot} onReply={onReply} />}
    {open && <ExecutionDialog info={info} close={() => setOpen(false)} inChat />}
  </>;
}
