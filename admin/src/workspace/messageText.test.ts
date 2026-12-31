import { expect, it } from "vitest";
import { outputText, userText } from "./messageText";

it("keeps known credential names and uses a neutral label for anonymous masks", () => {
  expect(outputText("凭证「deploy_key」 [REDACTED]")).toBe("凭证「deploy_key」 「已隐藏的凭证」");
  expect(userText("原文 [REDACTED]")).toBe("原文 [REDACTED]");
});
