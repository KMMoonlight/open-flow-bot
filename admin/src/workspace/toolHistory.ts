import type { Message } from "@/types";
import { messageBody, reasoningText } from "./messageText";

export type ToolCall = { id?: string; name?: string; arguments?: unknown; function?: { name?: string; arguments?: unknown } };
export function callsOf(message: Message): ToolCall[] {
  return Array.isArray(message.tool_calls) ? message.tool_calls as ToolCall[] : [];
}

export function toolHistory(messages: Message[]) {
  const awaiting = new Map<string,ToolCall[]>();
  const pairs = new Map<ToolCall,Message>();
  const matched = new Set<number>();
  for (const message of messages) {
    if (!message.turn_id) continue;
    const key = (id: string) => JSON.stringify([message.turn_id,id]);
    if (message.role === "assistant") {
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
  const groups = new Map<ToolCall, ToolCall[]>();
  let group: ToolCall[] | undefined;
  let turn: string | null = null;
  for (const message of messages) {
    if (message.turn_id !== turn) group = undefined;
    turn = message.turn_id;
    if (message.role === "tool" && matched.has(message.seq) && !message.attachments?.length) continue;
    if (!turn || message.role !== "assistant") {
      group = undefined;
      continue;
    }
    if (messageBody(message) || reasoningText(message.reasoning) || message.attachments?.length || message.revisions?.length) {
      group = undefined;
    }
    for (const call of callsOf(message)) {
      if (pairs.get(call)?.approval) {
        group = undefined;
        continue;
      }
      if (!group) {
        group = [];
        groups.set(call, group);
      }
      group.push(call);
    }
    if (message.delivery || message.outputs?.length) group = undefined;
  }
  return { pairs, matched, groups };
}
