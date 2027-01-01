import { describe, expect, it } from "vitest";
import type { TeamPage } from "@/api-types/TeamPage";
import { memberLabeler, mergeTimeline } from "./teamTimeline";

function page(first: number, last: number, state: string): TeamPage {
  return {
    team: {
      id: "group", name: "test", coordinator_id: "a", allow_files: false, auto_approve_executors: false,
      revision: 1, created_at: "", updated_at: "", my_role: "owner", my_status: "active",
      owner_name: "Alpha", shared: false, people_count: 1, pending_approvals: 0,
    },
    members: [], people: [], active: state === "running", has_boards: false, has_more: first > 1,
    can_send: true, can_manage: true,
    messages: Array.from({ length: last - first + 1 }, (_, i) => ({
      id: String(first + i), seq: first + i, role: "user", author_id: null, display_name: null,
      content: "test", mentions: [], quotes: [], files: [], created_at: "",
    })),
    assignments: [{
      id: "task", bot_id: "a", session_id: "session", message_id: "30", display_name: "审查",
      role: "", status: state, approval: "approved", requested_by: null, approved_by: null,
      created_at: "", reason: null, model: null, provider: null, estimated: false,
      cost_usd: null, response_id: null, input_tokens: 0, output_tokens: 0, started_at: null, finished_at: null,
    }],
  };
}
describe("team timeline", () => {
  it("keeps a user-chosen Default distinct from the system assistant", () => {
    const label = memberLabeler([
      { bot_id: "a", display_name: "默认助手" },
      { bot_id: "b", display_name: "Default" },
    ]);
    expect(label("默认助手", "a")).toBe("默认助手");
    expect(label("Default", "b")).toBe("Default");
  });
  it("distinguishes historical aliases and matching short IDs", () => {
    const a = { display_name: "同事", bot_id: "aaaaaa123456" };
    const b = { display_name: "同事", bot_id: "bbbbbb123456" };
    const label = memberLabeler([a, { ...b, display_name: "审查" }], [a, b]);
    expect(label("同事", a.bot_id)).not.toBe(label("同事", b.bot_id));
    expect(label("审查", b.bot_id)).toBe("审查");
    expect(label("审查", b.bot_id, true)).toBe("审查 · 123456");
    expect(label("同事", a.bot_id, true)).toBe("同事 · a123456");
  });
  it("merges overlapping pages and updates an existing assignment", () => {
    const history = mergeTimeline(page(1, 10, "running"), page(11, 60, "running"));
    const updated = mergeTimeline(history, page(13, 62, "completed"));
    expect(updated.messages.map(m => m.seq)).toEqual(Array.from({ length: 62 }, (_, i) => i + 1));
    expect(updated.assignments.map(a => a.status)).toEqual(["completed"]);
    expect(updated.has_more).toBe(false);
    expect(updated.active).toBe(false);
  });
  it("separates different groups", () => {
    const next = page(50, 60, "running");
    next.team.id = "other";
    expect(mergeTimeline(page(1, 10, "completed"), next)).toBe(next);
  });
});
