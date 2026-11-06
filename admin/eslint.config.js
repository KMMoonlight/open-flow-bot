import js from "@eslint/js";
import globals from "globals";
import reactHooks from "eslint-plugin-react-hooks";
import tseslint from "typescript-eslint";

// 目标是"守住趋势不掉"，不是"一次把历史问题全清"：
// - error 只放真正会掩盖 bug 的规则（未定义变量、hooks 顺序）
// - exhaustive-deps 先设 warn：现有代码里缺依赖的地方不少，一上来设 error 会挡住 CI
export default tseslint.config(
  { ignores: ["dist", "node_modules", "playwright-report", "test-results"] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    files: ["**/*.{ts,tsx}"],
    languageOptions: {
      ecmaVersion: 2022,
      globals: { ...globals.browser, ...globals.node },
    },
    plugins: { "react-hooks": reactHooks },
    rules: {
      ...reactHooks.configs.recommended.rules,
      // 这三条是 React 19 的新规则，现有代码有 20 多处既有写法会触发。
      // 设成 warn 而不是 off：允许继续写，但新代码会看到提示，CI 也不会一上来就红。
      "react-hooks/exhaustive-deps": "warn",
      "react-hooks/set-state-in-effect": "warn",
      "react-hooks/refs": "warn",
      // 历史代码里有大量 `as` 与未使用参数；这两条先降级为 warn。
      "@typescript-eslint/no-explicit-any": "off",
      "@typescript-eslint/no-unused-vars": [
        "warn",
        { argsIgnorePattern: "^_", varsIgnorePattern: "^_" },
      ],
    },
  },
  {
    // 校验脚本在 page.evaluate() 里跑浏览器代码，两套全局都要有。
    files: ["scripts/**/*.mjs"],
    languageOptions: { globals: { ...globals.node, ...globals.browser } },
  },
);
