import { describe, expect, it } from "vitest";
import { followUpChoice } from "./followUp";
import { instructionStatus } from "./InstructionPanel";

const active = {
  target: "t1", preferred: "queue", choice: null,
  hasText: false, hasFiles: false, queueAvailable: true,
};
const correction = { ...active, hasText: true, choice: { turnId: "t1", mode: "direct" as const } };

describe("busy composer", () => {
  it("uses the account mode for new text, defaulting to the queue", () => {
    for (const preferred of ["queue", "unknown", undefined]) {
      expect(followUpChoice({ ...active, preferred })).toEqual({ expired: false, direct: false, canChoose: true });
    }
    expect(followUpChoice({ ...active, preferred: "direct" }).direct).toBe(true);
  });

  it("keeps a one-message choice during edits or a preference refresh", () => {
    expect(followUpChoice(correction).direct).toBe(true);
    const alternative = { ...active, preferred: "direct", choice: { turnId: "t1", mode: "queue" as const } };
    expect(followUpChoice(alternative).direct).toBe(false);
    expect(followUpChoice({ ...alternative, hasText: true }).direct).toBe(false);
    expect(followUpChoice({ ...alternative, choice: null }).direct).toBe(true);
  });

  it("preserves text targeted at the old turn during a handoff or completion", () => {
    for (const target of [null, "t2"]) {
      expect(followUpChoice({ ...correction, target })).toEqual({ expired: true, direct: false, canChoose: false });
      expect(followUpChoice({ ...correction, target, hasText: false }).expired).toBe(false);
    }
  });

  it("keeps attachments and drafts started while idle as separate tasks", () => {
    expect(followUpChoice({ ...active, preferred: "direct", hasFiles: true }).direct).toBe(false);
    expect(followUpChoice({ ...active, preferred: "direct", hasText: true,
      choice: { mode: "queue", turnId: null } }).direct).toBe(false);
  });

  it("requires an explicit queue choice when a correction gains a file", () => {
    const withFile = { ...correction, hasFiles: true };
    expect(followUpChoice(withFile).direct).toBe(true);
    expect(followUpChoice({ ...withFile, target:"t2", hasText:false }).expired).toBe(true);
    expect(followUpChoice({ ...withFile, choice:{ turnId:"t1", mode:"queue" } }).direct).toBe(false);
  });

  it("presents only enabled actions", () => {
    expect(followUpChoice({ ...active, target: null, preferred: "direct" })).toEqual({
      expired: false, direct: false, canChoose: false,
    });
    expect(followUpChoice({ ...active, queueAvailable: false })).toEqual({
      expired: false, direct: true, canChoose: false,
    });
  });

  it("distinguishes acknowledged, retained and uncertain instructions", () => {
    const statuses = ["pending", "sending", "applied", "not_applied", "unconfirmed", "unknown"];
    expect(statuses.map(status => instructionStatus({ status }))).toEqual([
      "待加入", "等待模型回执", "本轮已接收", "未加入本轮", "送达状态未知", "送达状态未知",
    ]);
  });
});
