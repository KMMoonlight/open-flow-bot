import { describe, expect, it } from "vitest";
import { shapePaths, clayValue, parseClay, shapeIds, tones } from "./clay";

describe("助手头像", () => {
  it("20 种轮廓和 10 种颜色可以任意组合并读回", () => {
    expect(new Set(Object.values(shapePaths)).size).toBe(20);
    expect(new Set(tones).size).toBe(10);
    const values = new Set<string>();
    for (const shape of shapeIds) {
      for (const tone of tones.keys()) {
        const value = clayValue(shape, tone);
        expect(parseClay(value)).toEqual({ shape, tone });
        values.add(value);
      }
    }
    expect(values.size).toBe(200);
  });

  it("已有的五种固定头像保持原来的配色和标识", () => {
    const legacy = ["cloud", "drop", "pillow", "mochi", "dome"] as const;
    legacy.forEach((shape, index) => {
      const value = `clay:${shape}`;
      expect(parseClay(value)).toEqual({ shape, tone: index + 1 });
      expect(clayValue(shape, index + 1)).toBe(value);
    });
  });

  it("自动、其他头像和无效组合沿用自动分配", () => {
    for (const value of [null, "", "face:2", "photo:abc", "clay:cat", "clay:cloud:10", "clay:cat:5:6", "clay:unknown:2"]) {
      expect(parseClay(value)).toBeNull();
    }
  });
});
