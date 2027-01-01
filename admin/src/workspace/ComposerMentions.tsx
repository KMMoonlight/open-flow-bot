import { tr, useTranslation } from "@/i18n";
import { useLayoutEffect, useMemo, useRef } from "react";
import { BookOpen, FileText, FolderOpen, History, ListChecks, MessageCircleQuestion, SquarePen, Terminal } from "lucide-react";
import { api } from "@/api";
import { useAuth } from "@/auth";
import { useAsync } from "@/hooks";
import type { StartView } from "@/api-types/StartView";
import type { Skill, StoredFile } from "@/types";
import { commandOptions, matchingChats, type CommandActions } from "./slashCommands";
import { useWorkspace } from "./WorkspaceContext";
import { duplicateLabels } from "./duplicateLabels";
import { stamp } from "./executionText";

const icons = { workspace: FolderOpen, file: FileText, skill: BookOpen, command: Terminal, chat: History };
const commandIcons = new Map([
  ["/new", SquarePen], ["/resume", History], ["/plan", ListChecks], ["/btw", MessageCircleQuestion], ["/side", MessageCircleQuestion],
]);

export interface MentionCandidate {
  id: string;
  label: string;
  meta: string;
  insert: string;
  kind: "workspace" | "file" | "skill" | "command" | "chat";
}

export interface MentionTrigger {
  mode: "@" | "/" | "history";
  start: number;
  query: string;
}

export function detectTrigger(text: string, caret: number): MentionTrigger | null {
  const history = text.match(/^\s*\/resume\s+([\s\S]*)$/);
  if (history) return { mode: "history", start: 0, query: history[1] };
  const before = text.slice(0, caret);
  const slash = caret === text.length && before.match(/^\/([^\s/]{0,32})$/);
  if (slash) return { mode: "/", start: 0, query: slash[1] };
  const at = before.match(/(?:^|\s)@([^\s@"']{0,40})$/);
  if (at) {
    const query = at[1];
    const start = before.length - query.length - 1;
    return { mode: "@", start, query };
  }
  return null;
}

export function useMentionCandidates(
  trigger: MentionTrigger | null,
  actions: CommandActions,
  botId?: string,
): MentionCandidate[] {
  const { token } = useAuth();
  const { recentChats, botNames } = useWorkspace();
  const mode = trigger?.mode ?? null;

  const workspaceFiles = useAsync(
    async (signal) => {
      if (mode !== "@" || !token) return null;
      try {
        return await api.get<StartView>("/v1/workspace/start", token, { bot_id: botId, files: true }, signal);
      } catch {
        return null;
      }
    },
    [mode, token, botId],
  );

  const savedFiles = useAsync(
    async (signal) => {
      if (mode !== "@" || !token) return null;
      try {
        const res = await api.get<{ files?: StoredFile[] } | StoredFile[]>("/v1/files", token, { limit: 12 }, signal);
        return Array.isArray(res) ? res : (res.files ?? []);
      } catch {
        return null;
      }
    },
    [mode, token],
  );

  const skills = useAsync(
    async (signal) => {
      if (mode !== "/" || !token) return null;
      try {
        const res = await api.get<{ skills?: Skill[] } | Skill[]>("/v1/skills", token, undefined, signal);
        return Array.isArray(res) ? res : (res.skills ?? []);
      } catch {
        return null;
      }
    },
    [mode, token],
  );

  const translate = useTranslation();
  return useMemo<MentionCandidate[]>(() => {
    if (!trigger) return [];
    const q = trigger.query.toLowerCase();
    if (trigger.mode === "history") {
      const chats = matchingChats(recentChats.items, recentChats.current, q).map(chat => ({
        id: chat.id,
        label: chat.title || translate("新对话"),
        meta: [botNames.get(chat.bot_id), stamp(chat.updated_at)].filter(Boolean).join(" · "),
      }));
      const key = (chat: typeof chats[number]) => JSON.stringify([chat.label, chat.meta]);
      const duplicates = duplicateLabels(chats.map(key));
      return chats.map(chat => ({
        ...chat, kind: "chat", insert: "",
        meta: duplicates.has(key(chat)) ? chat.meta + " · " + chat.id.slice(0, 6) : chat.meta,
      }));
    }
    const matches = (s: string) => !q || s.toLowerCase().includes(q);
    if (trigger.mode === "@") {
      const seen = new Set<string>();
      const out: MentionCandidate[] = [];
      for (const name of workspaceFiles.data?.files ?? []) {
        if (!matches(name) || seen.has(name)) continue;
        seen.add(name);
        out.push({
          id: "ws:" + name,
          label: name,
          meta: translate("工作区"),
          insert: `@"${name}" `,
          kind: "workspace",
        });
      }
      for (const file of savedFiles.data ?? []) {
        if (!matches(file.name) || seen.has(file.name)) continue;
        seen.add(file.name);
        out.push({
          id: "file:" + file.id,
          label: file.name,
          meta: translate("我的文件"),
          insert: `@"${file.name}" `,
          kind: "file",
        });
      }
      return out.slice(0, 8);
    }

    const candidates: MentionCandidate[] = commandOptions(actions, q).map(item => ({
      id: "command:" + item.name, label: "/" + item.name, meta: item.label,
      insert: "/" + item.name + " ", kind: "command",
    }));
    for (const skill of skills.data ?? []) {
      if (!matches(skill.name + " " + (skill.description ?? ""))) continue;
      candidates.push({
        id: "skill:" + skill.name,
        label: "/" + skill.name,
        meta: skill.description || translate("技能"),
        insert: translate("使用技能「{0}」：", skill.name),
        kind: "skill",
      });
    }
    return candidates;
  }, [translate, trigger, workspaceFiles.data, savedFiles.data, skills.data, actions, recentChats, botNames]);
}

export function ComposerMentions({
  id,
  trigger,
  candidates,
  activeIndex,
  onSelect,
  onHover,
}: {
  id: string;
  trigger: MentionTrigger | null;
  candidates: MentionCandidate[];
  activeIndex: number;
  onSelect: (item: MentionCandidate) => void;
  onHover: (index: number) => void;
}) {
  const safeIndex = Math.min(activeIndex, candidates.length - 1);
  const menu = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    menu.current?.children[safeIndex]?.scrollIntoView({ block: "nearest" });
  }, [safeIndex, trigger?.mode, trigger?.query]);
  if (!trigger || candidates.length === 0) return null;

  return (
    <div id={id} ref={menu} className="ws-mention-menu" role="listbox"
      aria-label={trigger.mode === "@" ? tr("引用文件") : trigger.mode === "history" ? tr("历史对话") : tr("命令与技能")}>
      {candidates.map((item, index) => {
        const Icon = item.kind === "command" ? commandIcons.get(item.label) ?? Terminal : icons[item.kind];
        return (
          <button
            key={item.id}
            id={id + "-" + index}
            type="button"
            role="option"
            aria-selected={index === safeIndex}
            data-active={index === safeIndex}
            className="ws-mention-item"
            onMouseDown={(event) => {
              event.preventDefault();
            }}
            onClick={() => onSelect(item)}
            onMouseMove={() => onHover(index)}
          >
            <Icon size={16} strokeWidth={1.5} className="shrink-0 text-ink-muted" />
            <span className={item.kind === "command" || item.kind === "skill" ? "truncate font-mono font-medium" : "truncate font-medium"}>{item.label}</span>
            <small>{item.meta}</small>
          </button>
        );
      })}
    </div>
  );
}
