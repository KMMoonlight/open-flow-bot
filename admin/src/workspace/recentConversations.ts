import type { ConversationSummary } from "@/types";

export function recentConversations(all: ConversationSummary[], active?: string, unread?: ReadonlyMap<string, number>, order: "list" | "recent" = "list") {
  const byId = new Map(all.map(item => [item.id, item]));
  const groups = new Map<string, ConversationSummary & { unreadCount?: number }>();
  let current = active;
  const ordered = order === "recent" ? [...all].sort((a, b) => b.updated_at.localeCompare(a.updated_at)) : all;
  for (const item of ordered) {
    let source = item;
    const visited = new Set<string>();
    while (source.revision_of && !source.pinned_at) {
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
    const count = (groups.get(source.id)?.unreadCount ?? 0) + (unread?.get(item.id) ?? 0);
    groups.set(source.id, count ? { ...source, unreadCount: count } : source);
  }
  return { items: Array.from(groups.values()), current };
}

export function unreadByBot(recent: ReturnType<typeof recentConversations>["items"]) {
  const byBot = new Map<string, { count: number; conversationId: string }>();
  for (const chat of recent) {
    if (!chat.unreadCount) continue;
    const existing = byBot.get(chat.bot_id);
    if (existing) existing.count += chat.unreadCount;
    else byBot.set(chat.bot_id, { count: chat.unreadCount, conversationId: chat.id });
  }
  return byBot;
}
