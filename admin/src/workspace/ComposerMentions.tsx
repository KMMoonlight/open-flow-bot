import { useMemo } from "react";
import { BookOpen, FileText, FolderOpen, Terminal } from "lucide-react";
import { api } from "@/api";
import { useAuth } from "@/auth";
import { useAsync } from "@/hooks";
import type { StartView } from "@/api-types/StartView";
import type { Skill, StoredFile } from "@/types";

export interface MentionCandidate {
  id: string;
  label: string;
  meta: string;
  insert: string;
  kind: "workspace" | "file" | "skill" | "command";
}

export interface MentionTrigger {
  mode: "@" | "/";
  start: number;
  query: string;
}

export function detectTrigger(text: string, caret: number): MentionTrigger | null {
  const before = text.slice(0, caret);
  const slash = before.match(/^\/([^\s/]{0,32})$/);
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
  reviewEnabled?: boolean,
  botId?: string,
): MentionCandidate[] {
  const { token } = useAuth();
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

  return useMemo<MentionCandidate[]>(() => {
    if (!trigger) return [];
    const q = trigger.query.toLowerCase();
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
          meta: "工作区",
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
          meta: "我的文件",
          insert: `@"${file.name}" `,
          kind: "file",
        });
      }
      return out.slice(0, 8);
    }

    const cmds: MentionCandidate[] = [];
    if (reviewEnabled && matches("review 验收")) {
      cmds.push({
        id: "cmd:review",
        label: "/review",
        meta: "完成后由我验收",
        insert: "/review ",
        kind: "command",
      });
    }
    for (const skill of skills.data ?? []) {
      if (!matches(skill.name + " " + (skill.description ?? ""))) continue;
      cmds.push({
        id: "skill:" + skill.name,
        label: "/" + skill.name,
        meta: skill.description || "技能",
        insert: `使用技能「${skill.name}」：`,
        kind: "skill",
      });
    }
    return cmds.slice(0, 8);
  }, [trigger, workspaceFiles.data, savedFiles.data, skills.data, reviewEnabled]);
}

export function ComposerMentions({
  trigger,
  candidates,
  activeIndex,
  onSelect,
  onHover,
}: {
  trigger: MentionTrigger | null;
  candidates: MentionCandidate[];
  activeIndex: number;
  onSelect: (item: MentionCandidate) => void;
  onHover: (index: number) => void;
}) {
  if (!trigger || candidates.length === 0) return null;

  const safeIndex = Math.min(activeIndex, candidates.length - 1);

  return (
    <div className="ws-mention-menu" role="listbox" aria-label={trigger.mode === "@" ? "引用文件" : "快捷指令与技能"}>
      {candidates.map((item, index) => {
        const Icon =
          item.kind === "workspace"
            ? FolderOpen
            : item.kind === "file"
              ? FileText
              : item.kind === "skill"
                ? BookOpen
                : Terminal;
        return (
          <button
            key={item.id}
            type="button"
            role="option"
            aria-selected={index === safeIndex}
            data-active={index === safeIndex}
            className={item.id === "cmd:review" ? "ws-mention-item ws-review-command" : "ws-mention-item"}
            onMouseDown={(event) => {
              event.preventDefault();
            }}
            onClick={() => onSelect(item)}
            onMouseEnter={() => onHover(index)}
          >
            <Icon size={16} strokeWidth={1.5} className="shrink-0 text-ink-muted" />
            <span className="truncate font-medium">{item.label}</span>
            <small>{item.meta}</small>
          </button>
        );
      })}
    </div>
  );
}
