import { describe, expect, it } from "vitest";
import { initialAssignments, namedAssignments } from "./delegationDraft";

const bots = [
  { id: "dev", name: "开发" },
  { id: "web", name: "开发前端" },
  { id: "audit", name: "审查" },
  { id: "ops", name: "ops" },
];
function plan(text: string, members = bots) {
  return initialAssignments(text, namedAssignments(text, members), members, "dev");
}

describe("chat delegation", () => {
  it("keeps the longest match and the order of the request", () => {
    const tasks = plan("＠审查：检查风险。@开发前端 实现页面");
    expect(tasks).toEqual([
      { owner: "audit", goal: "检查风险", depends: [] },
      { owner: "web", goal: "实现页面", depends: [] },
    ]);
  });
  it("keeps email addresses intact and ignores partial Latin names", () => {
    expect(namedAssignments("联系 mail@ops.net 或 @opsteam", bots)).toEqual([]);
    expect(namedAssignments("请@开发 联系 mail@ops.net，@ops 跟进", bots)).toEqual([
      { owner: "dev", goal: "联系 mail@ops.net" },
      { owner: "ops", goal: "跟进" },
    ]);
  });
  it("keeps each request for the same person", () => {
    expect(plan("@开发 核价，@审查 查漏；@开发 校对数量。")[0]).toMatchObject({ owner: "dev", goal: "核价；校对数量" });
  });
  it("offers a second person when the author is named for independent review", () => {
    expect(plan("@开发 写方案，另请独立复核")).toMatchObject([
      { owner: "dev", depends: [] },
      { owner: "audit", depends: ["part1"] },
    ]);
    expect(plan("请审查 @审查 独立复核")).toMatchObject([{ owner: "dev" }, { owner: "audit", depends: ["part1"] }]);
  });
  it("keeps one available assistant when there is no reviewer", () => {
    expect(plan("@开发 给出建议并独立复核", bots.slice(0, 1)).map((t) => t.owner)).toEqual(["dev"]);
  });
  it("keeps every named task available for explicit selection", () => {
    const members = Array.from({ length: 8 }, (_, i) => ({ id: "m" + i, name: "成员" + i }));
    expect(plan(members.map((v) => "@" + v.name + " 核对").join("，"), members)).toHaveLength(8);
  });
});
