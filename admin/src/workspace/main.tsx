import { WorkspaceApp } from "./App";
import { renderDesktop } from "@/renderDesktop";
import "./workspace.css";

renderDesktop(
  <>
    <link rel="manifest" href="/manifest.webmanifest" />
    <WorkspaceApp />
  </>,
);
