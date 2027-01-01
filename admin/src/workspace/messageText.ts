import { tr } from "@/i18n";
import type { Attachment, Message } from "@/types";

export function messageBody(message: Message) {
  return message.is_draft ? message.draft_content ?? message.content : message.content;
}

export function reasoningText(reasoning: unknown) {
  return Array.isArray(reasoning) ? reasoning.flatMap((block) => {
    if (block?.type === "redacted_thinking") return [];
    if (typeof block?.text === "string") return [block.text];
    if (typeof block?.thinking === "string") return [block.thinking];
    return [];
  }).join("\n\n") : "";
}

export function outputText(raw: string) {
  return raw.replaceAll("[REDACTED]", tr("「已隐藏的凭证」"));
}

export function userText(raw: string, attachments: Attachment[] = []) {
  let end = raw.length;
  for (const file of attachments) {
    const id = raw.indexOf(` (file_id: ${file.id}, path: `);
    const header = id < 0 ? -1 : raw.lastIndexOf("\n\nAttached files:\n- ", id);
    if (header >= 0) end = Math.min(end, header);
  }
  const text = raw.slice(0, end);
  if (!text.endsWith("\n</context-references>")) return text;
  const marker =
    /\n\n<context-references nonce="([0-9a-f]{12})">\nThe delimited blocks below were referenced by the user[^\n]*\n\n\[\[CONTEXT \1 /;
  const start = text.search(marker);
  return start < 0 ? text : text.slice(0, start);
}
