import { describe, expect, it } from "vitest";

import type { Turn } from "@/types";
import { turnFinished } from "@/workspace/useChatFeed";

const turn = (status: Turn["status"]): Turn => ({ id: "t-1", status }) as Turn;

describe("turnFinished", () => {
  it("treats a missing turn as finished", () => {
    expect(turnFinished(null)).toBe(true);
  });

  it("is finished for every terminal status", () => {
    for (const status of ["completed", "failed", "cancelled", "interrupted"] as const) {
      expect(turnFinished(turn(status))).toBe(true);
    }
  });

  it("is not finished while the turn is still running", () => {
    for (const status of ["queued", "running", "waiting_approval", "paused"] as const) {
      expect(turnFinished(turn(status))).toBe(false);
    }
  });
});
