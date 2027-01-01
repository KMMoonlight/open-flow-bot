import type { Attachment, Message } from "@/types";
import { messageBody, reasoningText } from "./messageText";

export type ToolCall = { id?: string; name?: string; arguments?: unknown; function?: { name?: string; arguments?: unknown } };
type ProcessStep = string | ToolCall;
export function callsOf(message: Message): ToolCall[] {
  return Array.isArray(message.tool_calls) ? message.tool_calls as ToolCall[] : [];
}

export function toolHistory(messages: Message[], activeTurn?: string) {
  const awaiting = new Map<string,ToolCall[]>();
  const pairs = new Map<ToolCall,Message>();
  const matched = new Set<number>();
  const sent = new Map<string, { target: Message; files: Attachment[] }>();
  for (const message of messages) {
    if (!message.turn_id) continue;
    const key = (id: string) => JSON.stringify([message.turn_id,id]);
    if (message.role === "assistant") {
      if (message.turn_id !== activeTurn && !message.is_draft) {
        const earlier = sent.get(message.turn_id);
        if (earlier || message.attachments?.length) {
          const files = earlier?.files ?? [];
          if (message.attachments) files.push(...message.attachments);
          sent.set(message.turn_id, { target: message, files });
        }
      }
      for (const call of callsOf(message)) {
        if (!call.id) continue;
        const id = key(call.id);
        const list = awaiting.get(id) ?? [];
        list.push(call);
        awaiting.set(id,list);
      }
    } else if (message.role === "tool" && message.tool_call_id) {
      const call = awaiting.get(key(message.tool_call_id))?.shift();
      if (!call) continue;
      matched.add(message.seq);
      pairs.set(call,message);
    }
  }
  const groups = new Map<Message | ToolCall, ProcessStep[]>();
  let latest: ProcessStep[] | undefined;
  let group: ProcessStep[] | undefined;
  let turn: string | null = null;
  function append(anchor: Message | ToolCall, step: ProcessStep) {
    if (!group) {
      group = [];
      groups.set(anchor, group);
    }
    group.push(step);
    return group;
  }
  for (const message of messages) {
    if (message.turn_id !== turn) group = undefined;
    turn = message.turn_id;
    if (message.role === "tool" && matched.has(message.seq) && !message.attachments?.length) continue;
    if (message.role !== "assistant") {
      group = undefined;
      continue;
    }
    const active = turn === activeTurn;
    if (!turn || message.revisions?.length) group = undefined;
    const reasoning = reasoningText(message.reasoning);
    if (reasoning && active) {
      latest = [reasoning];
      groups.set(message, latest);
      group = undefined;
    } else if (reasoning) {
      append(message, reasoning);
    }
    if (messageBody(message) || message.attachments?.length) {
      group = undefined;
    }
    for (const call of callsOf(message)) {
      const approval = pairs.get(call)?.approval;
      const name = call.name || call.function?.name;
      if (!turn || (active && name === "memory") || (approval && (active || approval.status === "pending" || name === "ask_user"))) {
        group = undefined;
        groups.set(call, [call]);
        continue;
      }
      const section = append(call, call);
      if (active && pairs.has(call)) latest = section;
    }
    if (message.delivery || message.outputs?.length || message.revisions?.length) group = undefined;
  }
  return { pairs, matched, groups, latest, sent };
}
