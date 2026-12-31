import type { Settings } from "@/types";

export type SendMode = Settings["busy_send_mode"];
export type SendChoice = { mode: SendMode; turnId: string | null };

export function followUpChoice(options: {
  target: string | null; preferred: string | undefined; choice: SendChoice | null;
  hasText: boolean; hasFiles: boolean; queueAvailable: boolean;
}) {
  const { target, preferred, choice, hasText, hasFiles, queueAvailable } = options;
  const saved = choice && (hasText || hasFiles || choice.turnId === target) ? choice : null;
  const expired = !!(saved?.mode === "direct" && saved.turnId !== target && (hasText || hasFiles));
  const direct = !!target && !expired && (saved
    ? saved.mode === "direct" : !hasFiles && (preferred === "direct" || !queueAvailable));
  return { expired, direct, canChoose: !!target && queueAvailable && !expired };
}
