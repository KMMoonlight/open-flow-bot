import { tr } from "@/i18n";
import { PRODUCT_NAME } from "@/brand";
import { StrictMode, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { OpenFlowMark } from "@/components/BrandMark";
import "@/index.css";

function isMobileBrowser() {
  const { userAgentData } = navigator as Navigator & {
    userAgentData?: { mobile: boolean; platform: string };
  };
  return userAgentData?.mobile ||
    /^(Android|iOS)$/i.test(userAgentData?.platform ?? "") ||
    /Android|iPhone|iPad|iPod|Mobile|Tablet|Windows Phone|HarmonyOS|Silk\//i.test(navigator.userAgent) ||
    (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
}

export function renderDesktop(app: ReactNode, onStart?: () => void) {
  const root = createRoot(document.getElementById("root")!);
  if (isMobileBrowser()) {
    root.render(
      <main className="flex min-h-dvh flex-col items-center justify-center gap-4 bg-canvas p-6 text-center">
        <OpenFlowMark size={40} />
        <h1 className="text-page font-semibold text-ink">{tr("请在电脑上打开 {0}", PRODUCT_NAME)}</h1>
      </main>,
    );
    return;
  }
  root.render(<StrictMode>{app}</StrictMode>);
  onStart?.();
}
