import type { TeamPage } from "@/api-types/TeamPage";

type Identity = { bot_id: string; display_name: string };

export function memberLabeler(members: Identity[], assignments: Identity[] = []) {
  const names = new Map<string, Set<string>>();
  for (const member of [...members, ...assignments]) {
    const key = member.display_name;
    const ids = names.get(key) ?? new Set<string>();
    ids.add(member.bot_id);
    names.set(key, ids);
  }
  return (name: string, id: string, showId = false) => {
    const ids = names.get(name);
    if (!ids || (!showId && ids.size < 2)) return name;
    let length = 6;
    while (length < id.length && [...ids].some(other => other !== id && other.slice(-length) === id.slice(-length))) length++;
    return `${name} · ${id.slice(-length)}`;
  };
}

export function mergeTimeline(earlier: TeamPage, later: TeamPage): TeamPage {
  if (earlier.team.id !== later.team.id) return later;
  const messages = new Map(earlier.messages.map(m => [m.id, m]));
  for (const m of later.messages) messages.set(m.id, m);
  const assignments = new Map(earlier.assignments.map(a => [a.id, a]));
  for (const a of later.assignments) assignments.set(a.id, a);
  return { ...later, messages: [...messages.values()].sort((a, b) => a.seq - b.seq),
    assignments: [...assignments.values()], has_more: earlier.has_more && later.has_more };
}
