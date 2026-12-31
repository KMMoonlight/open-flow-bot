import { WorkspaceApp } from "./App";
import { renderDesktop } from "@/renderDesktop";
import "./workspace.css";

renderDesktop(
  <>
    <link rel="manifest" href="/manifest.webmanifest" />
    <WorkspaceApp />
  </>,
  () => {
    if (window.isSecureContext && "serviceWorker" in navigator) {
      void navigator.serviceWorker.register("/worker.js", { scope: "/", updateViaCache: "none" }).catch(() => {});
    }
  },
);
