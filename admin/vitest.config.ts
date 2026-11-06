import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    environment: "node",
    include: ["src/**/*.test.{ts,tsx}", "scripts/**/*.test.mjs"],
    // 前端测试只覆盖纯逻辑（api 错误映射、chat feed 状态机），不跑浏览器。
    globals: true,
  },
});
