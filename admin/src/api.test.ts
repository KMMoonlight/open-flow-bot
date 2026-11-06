import { describe, expect, it } from "vitest";

// 冒烟测试：证明 vitest 接好了。真正的行为测试在 PR 4.3（api 错误映射、chat feed）。
describe("test harness", () => {
  it("runs", () => {
    expect(1 + 1).toBe(2);
  });
});
