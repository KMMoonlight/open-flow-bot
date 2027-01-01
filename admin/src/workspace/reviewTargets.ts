import { tr } from "@/i18n";
import type { ChatOutput } from "@/api-types/ChatOutput";
import type { EditTarget } from "./drafts";
import type { TaskReview } from "@/api-types/TaskReview";
import type { Message } from "@/types";

export type EditChoice = { key:string; location?:string; source?:TaskReview; sha256?:string; edition?:number };

export function versionMessage(original: Message, turn: string | null) {
  const trail = original.revisions ?? [];
  const versions = trail.filter(v => v.status === "completed" && (v.text || v.outputs?.length || v.attachments.length));
  const current = versions.at(-1);
  const selected = turn === original.turn_id && turn ? null : versions.find(v=>v.turn_id===turn) ?? current;
  const message: Message = selected ? { ...original,
    id: selected.turn_id, conversation_id:selected.conversation_id, turn_id:selected.turn_id,
    content:selected.text ?? "", delivery:selected.delivery ?? undefined, outputs:selected.outputs ?? undefined,
    attachments:selected.attachments, reasoning:null, tool_calls:null, revisions:undefined,
  } : original;
  return { message, selected, versions, current, last:trail.at(-1) };
}

export const codeFile = (name: string) =>
  /\.(?:rs|go|tsx?|jsx?|mjs|cjs|vue|svelte|css|scss|py|swift|kt|java|cc|cpp|c|h|hpp|rb|php|sh|sql|yaml|yml|toml|json)$/i.test(name);

export function attachmentFiles(message: Message): ChatOutput[] {
  return (message.attachments ?? []).map(file => ({
    key: "file-" + file.id, kind: "attachment", path: file.name, size: file.size,
  }));
}

export function replyFiles(message: Message) {
  const files = new Map((message.outputs ?? []).map(file => [file.key, file]));
  for (const file of attachmentFiles(message)) files.set(file.key, file);
  return orderedOutputs([...files.values()], message.content);
}

export function workspaceFiles(review: TaskReview) {
  return review.files.filter(file =>
    ["added", "modified", "deleted"].includes(file.kind) && (file.can_download || file.can_diff)
  ).map(({ key, kind, path, size }) => ({ key, kind, path, size: size ?? 0 }));
}

export function orderedOutputs(files: ChatOutput[], text: string) {
  const score = (f: ChatOutput) => {
    const i = text.indexOf(f.path.split("/").at(-1)!);
    if (i >= 0) return i;
    if (/\.(pdf|docx|pptx|xlsx|csv|html?)$/i.test(f.path)) return text.length + 1;
    return text.length + 2;
  };
  return [...files].sort((a,b)=>score(a)-score(b));
}

export function revisionFeedback(target: EditTarget, text: string) {
  if (!target.key) return text.trim();
  const where = target.location ? ` · ${target.location}` : "";
  return `${target.path} · 版本 ${target.version.slice(0,12)}${where}\n${text.trim()}`;
}

export function feedbackSummary(text?: string | null) {
  if (!text) return null;
  const source = /^([^\n]+) · (?:版本|version) ([\da-f]{12})( · [^\n]+)?\n/.exec(text);
  return source
    ? { location: source[1] + (source[3] ?? ""), version: source[2], text: text.slice(source[0].length) }
    : { location: "", version: "", text };
}

export function sourceLines(text: string, diff: boolean) {
  let old = 0, next = 0, hunk = false;
  return text.split("\n").map((line, i) => {
    if (!diff) return { line, number:i+1, old:false, kind:"plain" };
    const header = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
    if (header) {
      old = Number(header[1]); next = Number(header[2]); hunk = true;
      return { line, number:0, old:false, kind:"hunk" };
    }
    if (!hunk || !line || !"+- ".includes(line[0])) return { line, number:0, old:false, kind:"meta" };
    const removed = line[0] === "-";
    if (!removed && line[0] !== "+") old++;
    return { line, number: removed ? old++ : next++, old:removed, kind:line[0] };
  });
}

export function lineRange(a: number, b: number, old = false) {
  const numbers = a === b ? String(a) : Math.min(a,b) + "–" + Math.max(a,b);
  return (old ? tr("变更前") : "") + tr("第 {0} 行", numbers);
}

export function cellName(row: number, column: number) {
  let name = "";
  for (let n = column + 1; n > 0; n = Math.floor((n-1)/26)) name = String.fromCharCode(65 + (n-1)%26) + name;
  return name + (row + 2);
}
