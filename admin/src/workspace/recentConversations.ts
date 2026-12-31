import type { ConversationSummary } from "@/types";

export function recentConversations(all: ConversationSummary[], active?: string) {
  const byId = new Map(all.map(item => [item.id, item]));
  const groups = new Map<string,ConversationSummary>();
  let current = active;
  for (const item of all) {
    let source = item;
    const visited = new Set<string>();
    while (source.revision_of) {
      visited.add(source.id);
      const parent = byId.get(source.revision_of);
      if (!parent || parent.bot_id !== item.bot_id) break;
      if (visited.has(parent.id)) {
        source = item;
        break;
      }
      source = parent;
    }
    if (active === item.id) current = source.id;
    groups.set(source.id, source);
  }
  return { items: Array.from(groups.values()), current };
}
