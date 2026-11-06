import { fileURLToPath } from "node:url";

import { defineConfig } from "vitest/config";

export default defineConfig({
  // 与 vite.config.ts 保持同一个 "@ → src" 别名，否则测试里 import "@/api" 解析不到。
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
  test: {
    // api.ts 会 dispatch window 事件，所以用 jsdom；纯格式化函数在两者下都能跑。
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}", "scripts/**/*.test.mjs"],
    // 前端测试只覆盖纯逻辑（api 错误映射、chat feed 状态机），不跑浏览器。
    globals: true,
  },
});
