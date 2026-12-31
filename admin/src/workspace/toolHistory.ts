import type { Message } from "@/types";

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
  const groups = new Map<string, ToolCall[]>();
  const process = new Map<number, ToolCall[]>();
  for (const message of messages) {
    if (!message.turn_id || message.role !== "assistant") continue;
    for (const call of callsOf(message)) {
      if (pairs.get(call)?.approval) continue;
      let list = groups.get(message.turn_id);
      if (!list) {
        list = [];
        groups.set(message.turn_id, list);
        process.set(message.seq, list);
      }
      list.push(call);
    }
  }
  return { pairs, matched, process };
}
