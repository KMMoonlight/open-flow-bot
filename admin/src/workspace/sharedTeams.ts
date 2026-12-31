import { api, ApiError } from "@/api";
import type { BotTeam } from "@/api-types/BotTeam";
import type { TeamPage } from "@/api-types/TeamPage";
import type { TeamMessage } from "@/api-types/TeamMessage";
import { desktop } from "@/desktop/bridge";
import { mergeTimeline } from "./teamTimeline";

export const sharedRoot = "/v1/shared-teams";
export const isSharedRoom = (id: string) => id.startsWith("st-");
export const teamBase = (id: string) => (isSharedRoom(id) ? sharedRoot : "/v1/teams") + "/" + encodeURIComponent(id);
export const onDesktop = () => !!(desktop && "local" in desktop && desktop.local);
export type ListedTeam = BotTeam & { unread_count?: number; membership_id?: string };
export type PostedMessage = TeamMessage & { person_mentions?: string[] };
export type RoomPage = TeamPage & {
  membership_id?: string;
  cursor?: number;
  read_seq?: number;
  bindings?: Record<string, string | null>;
};

export async function teamSources(token: string, signal: AbortSignal, gateway: boolean) {
  const sources: Array<Promise<ListedTeam[]>> = [];
  if (!gateway || onDesktop()) sources.push(api.get<ListedTeam[]>("/v1/teams", token, undefined, signal));
  if (gateway) sources.push(api.get<ListedTeam[]>(sharedRoot, token, undefined, signal));
  const results = await Promise.allSettled(sources);
  const failed = results.find(result => result.status === "rejected");
  if (failed && results.every(result => result.status === "rejected")) throw failed.reason;
  const groups = results.flatMap(result => result.status === "fulfilled" ? result.value : []);
  if (gateway) groups.sort((a, b) => b.updated_at.localeCompare(a.updated_at));
  return { groups, error: failed ? (results[0] === failed ? "本机群聊读取失败，请重试" : "共享群聊读取失败，请重试") : null };
}

export async function listTeams(token: string, signal: AbortSignal, gateway: boolean): Promise<ListedTeam[]> {
  return (await teamSources(token, signal, gateway)).groups;
}

export function mergeRoom(earlier: RoomPage, later: RoomPage): RoomPage {
  if (earlier.membership_id !== later.membership_id) return later;
  return mergeTimeline(earlier, later);
}

export async function readRoom(id: string, token: string, signal: AbortSignal, old: RoomPage | null, user?: string) {
  const base = teamBase(id);
  try {
    if (old?.membership_id && old.cursor !== undefined) {
      const query = { after: old.cursor, membership_id: old.membership_id };
      const delta = await api.get<{ events: unknown[]; membership_id: string }>(base + "/events", token, query, signal)
        .catch(error => {
          if (error instanceof ApiError && error.status === 409) return null;
          throw error;
        });
      if (!delta || delta.membership_id !== old.membership_id) old = null;
    }
    let fresh = await api.get<RoomPage>(base, token, undefined, signal);
    if (!fresh.messages.length) return fresh;
    const membership = (page: RoomPage) => page.membership_id ?? page.people.find(p => p.user_id === user)?.id;
    if (old && membership(old) !== membership(fresh)) old = null;
    const revisionChanged = old && fresh.membership_id && old.team.revision !== fresh.team.revision;
    const previous = (revisionChanged ? old?.messages.at(0) : old?.messages.at(-1))?.seq ?? fresh.read_seq;
    if (previous === undefined) return fresh;
    while (fresh.membership_id && fresh.has_more && fresh.messages[0].seq > previous) {
      const before = fresh.messages[0].seq;
      const page = await api.get<RoomPage>(base, token, { before_seq: before }, signal);
      if (membership(page) !== membership(fresh)) {
        return api.get<RoomPage>(base, token, undefined, signal);
      }
      if (page.team.revision !== fresh.team.revision) {
        throw new Error("群成员或设置有更新，请刷新后继续读取。");
      }
      if (!page.messages.length || page.messages[0].seq >= before) break;
      fresh = mergeRoom(page, fresh);
    }
    return !old || revisionChanged || fresh.messages[0].seq > previous ? fresh : mergeRoom(old, fresh);
  } catch (error) {
    if (error instanceof ApiError && [403, 404].includes(error.status)) return null;
    throw error;
  }
}

export function roomKey(kind: string, user: string, room: string, membership?: string) {
  return "wency.groups." + JSON.stringify([kind, desktop?.server ?? window.location.origin, user, room, membership]);
}

export function publication(page: TeamPage) {
  const mapped = page.members.filter(m => m.available && m.enabled).map(m => ({
    local: m.bot_id,
    published: {
      bot_id: "public-" + crypto.randomUUID(),
      display_name: m.display_name,
      role: m.role,
      avatar: m.avatar?.startsWith("clay:") ? m.avatar : null,
      allow_files: false,
    },
  }));
  return {
    mapping: Object.fromEntries(mapped.map(m => [m.published.bot_id, m.local])) as Record<string, string>,
    body: {
      client_team_id: crypto.randomUUID(),
      name: page.team.name,
      members: mapped.map(m => m.published),
      coordinator_id: mapped.find(m => m.local === page.team.coordinator_id)?.published.bot_id ?? mapped[0]?.published.bot_id,
      allow_files: false,
      auto_approve_executors: false,
    },
  };
}
