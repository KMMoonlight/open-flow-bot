export function deliveryDraft(value: string, enabled?: boolean) {
  const text = value.trim();
  const command = enabled && /^\/review(?:\s|$)/.test(text);
  return { text: command ? text.slice(7).trimStart() : text, require_review: !!command };
}

export function turnPayload(value: string, files: { id: string; copyLabel?: string }[], enabled?: boolean) {
  const draft = deliveryDraft(value, enabled);
  const copies = files.flatMap((file,i) => file.copyLabel ? [`附件 ${i+1} · ${file.copyLabel}`] : []);
  return {
    text: [...copies, draft.text || "请查看这些附件。"].join("\n"),
    attachments: files.map(file => file.id),
    ...(draft.require_review && { require_review: true }),
  };
}

export function quoteReply(content: string, modify: boolean, latest: boolean) {
  if (modify && latest) return "请修改上一条回复，";
  const quote = content.replace(/^/gm, "> ");
  return quote + (modify ? "\n\n请修改这段内容，" : "\n\n");
}
