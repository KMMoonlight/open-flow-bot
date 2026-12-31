import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { WorkspaceApp } from "./App";
import "@/index.css";
import "./workspace.css";

createRoot(document.getElementById("root")!).render(<StrictMode><WorkspaceApp /></StrictMode>);

if (window.isSecureContext && "serviceWorker" in navigator) {
  void navigator.serviceWorker.register("/worker.js", { scope: "/", updateViaCache: "none" }).catch(() => {});
}
