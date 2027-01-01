import { tr } from "@/i18n";
export const sideCommandPattern = /^\/(?:side|btw)(?:\s+([\s\S]*))?$/;
export function operationOutcome(text: string, canCheck: boolean) {
  const reply = text.trim().toLowerCase();
  if (reply === "已生效" || reply === "applied") return "applied";
  if (reply === "未生效" || reply === "missing") return "missing";
  if (canCheck && (reply === "核对文件" || reply === "check file")) return "check";
}

export const resumeCommandPattern = /^(?:请)?(?:继续(?:执行|任务|说|写|做)?|接着[说写做])(?:吧)?[。！!]?$/;

export function turnPayload(value: string, files: { id: string; copyLabel?: string }[], retryLegacyReview = false) {
  const text = value.trim();
  const content = retryLegacyReview ? text.replace(/^\/review(?:\s+|$)/, "") : text;
  const copies = files.flatMap((file,i) => file.copyLabel ? [tr("附件 {0} · {1}", i+1, file.copyLabel)] : []);
  return {
    text: (/^\/plan\s/.test(content) ? [content, ...copies] : [...copies, content || "请查看这些附件。"]).join("\n"),
    attachments: files.map(file => file.id),
    ...(retryLegacyReview && { require_review: true }),
  };
}

export function versionDraft(content: string) {
  return content.replace(/^/gm, "> ") + tr("\n\n请修改这段内容，");
}
