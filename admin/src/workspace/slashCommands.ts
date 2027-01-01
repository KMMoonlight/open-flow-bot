import { tr } from "@/i18n";
import type { ConversationSummary } from "@/types";
import { sideCommandPattern } from "./delivery";

export type CommandActions = {
  start: (text: string) => void;
  ask?: (question: string) => void;
  resume?: () => void;
  busy?: boolean;
};

export function slashCommand(value: string) {
  const text = value.trim();
  if (!text.startsWith("/")) return null;
  const side = text.match(sideCommandPattern);
  if (side) return { name: "btw" as const, argument: side[1] ?? "" };
  const [word] = text.split(/\s/, 1);
  const names = ["new", "resume", "plan"] as const;
  const name = names.find(item => word === "/" + item);
  return name ? { name, argument: text.slice(word.length).trim() } : null;
}

export function commandOptions(actions: CommandActions, query: string) {
  const options = [
    { name: "new", label: tr("新对话，可接首条消息") },
    { name: "resume", label: actions.resume ? tr("继续当前任务") : tr("按标题或 ID 查找对话") },
    { name: "plan", label: tr("只读规划，确认后执行") },
    { name: "btw", label: tr("侧问 · 单独计量"), enabled: !!actions.ask },
    { name: "side", label: tr("单独提问"), enabled: !!actions.ask && !!query },
  ];
  return options.filter(item => item.enabled !== false && (item.name.startsWith(query) || item.label.includes(query)));
}

export function matchingChats(chats: ConversationSummary[], current: string | undefined, query: string) {
  const term = query.trim().toLowerCase();
  const others = chats.filter(chat => chat.id !== current);
  if (!term) return others;
  const exact = others.filter(chat => chat.id === term || chat.title.toLowerCase() === term);
  return exact.length ? exact : others.filter(chat => chat.title.toLowerCase().includes(term) || chat.id.startsWith(term));
}
