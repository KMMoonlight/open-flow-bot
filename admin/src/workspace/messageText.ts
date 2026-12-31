import type { Attachment } from "@/types";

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
