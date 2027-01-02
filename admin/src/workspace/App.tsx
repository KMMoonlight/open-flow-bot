import { tr, useLocale } from "@/i18n";
import { BrowserRouter, Navigate, Route, Routes, useParams, useSearchParams } from "react-router-dom";
import { AuthProvider } from "@/auth";
import { useTheme } from "@/theme";
import { ToastProvider } from "@/components/ui";
import { ProtectedRoute, NotFoundPage } from "@/components/RouteGuards";
import { LoginPage } from "@/pages/Login";
import { WorkspaceShell } from "./WorkspaceShell";
import { SettingsLayout } from "./SettingsLayout";
import { WorkspaceHome } from "./Home";
import { WorkspaceChat } from "./Chat";
import { lazy, Suspense } from "react";
import { ApprovalDetail } from "./ApprovalDetail";
import "./upgrade.css";
import "./progress.css";
import { WorkspaceConnections } from "./Connections";
import { ConversationsPage } from "@/pages/Conversations";
import { FilesPage } from "@/pages/Files";

const FilePage = lazy(() => import("./OutputPreview").then(m => ({ default: m.FilePage })));
const BotsPage = lazy(() => import("@/pages/Bots").then(m => ({ default: m.BotsPage })));
const JobsPage = lazy(() => import("@/pages/Jobs").then(m => ({ default: m.JobsPage })));
const McpPage = lazy(() => import("@/pages/Mcp").then(m => ({ default: m.McpPage })));
const SkillsPage = lazy(() => import("@/pages/Skills").then(m => ({ default: m.SkillsPage })));
const SnapshotsPage = lazy(() => import("@/pages/Snapshots").then(m => ({ default: m.SnapshotsPage })));
const HooksPage = lazy(() => import("@/pages/Hooks").then(m => ({ default: m.HooksPage })));
const AccountPage = lazy(() => import("@/pages/Account").then(m => ({ default: m.AccountPage })));
const DevicesPage = lazy(() => import("@/pages/Devices").then(m => ({ default: m.DevicesPage })));
const SettingsPage = lazy(() => import("@/pages/Settings").then(m => ({ default: m.SettingsPage })));
const TeamRoom = lazy(() => import("./Teams").then(m => ({ default: m.TeamRoom })));
const Teams = lazy(() => import("./Teams").then(m => ({ default: m.Teams })));
function Alias({ to, field, value }: { to: string; field: string; value?: string }) {
  const [params] = useSearchParams();
  const { id, section } = useParams();
  const next = new URLSearchParams(params);
  next.set(field, value || id || section || "");
  return <Navigate replace to={{ pathname: to, search: next.toString() }} />;
}
function ApprovalRoute(){return <ApprovalDetail id={useParams().id!}/>;}
export function WorkspaceApp() {
  useLocale();
  useTheme();
  return <BrowserRouter><AuthProvider><ToastProvider><Routes>
    <Route path="/login" element={<LoginPage />} />
    <Route element={<ProtectedRoute />}>
      <Route path="files/preview/:id/:key?" element={<Suspense fallback={<p role="status">{tr("正在打开预览…")}</p>}><FilePage /></Suspense>} />
      <Route element={<WorkspaceShell />}>
      <Route index element={<WorkspaceHome />} />
      <Route path="share" element={<Navigate to="/" replace />} />
      <Route path="conversations/:id" element={<WorkspaceChat />} />
      <Route path="bots" element={<BotsPage />} />
      <Route path="teams" element={<Teams />} />
      <Route path="projects/*" element={<Navigate to="/teams" replace />} />
      <Route path="teams/:id/boards" element={<Navigate to=".." relative="path" replace />} />
      <Route path="teams/:id" element={<TeamRoom />} />
      <Route path="jobs" element={<JobsPage />} />
      <Route path="jobs/runs" element={<JobsPage history />} />
      {["executions", "subagents", "approvals", "notifications"].map(path =>
        <Route key={path} path={path} element={<Navigate to="/conversations" replace />} />)}
      <Route path="files/check/:id" element={<Alias to="/files" field="preview" value="" />} />
      <Route path="files/deliveries" element={<Navigate to="/files" replace />} />
      <Route path="files" element={<FilesPage />} />
      <Route path="connections/:section" element={<Alias to="/connections" field="type" />} />
      <Route path="mcp" element={<McpPage />} />
      <Route path="secrets" element={<Navigate to="/connections?type=credentials" replace />} />
      <Route path="approvals/:id" element={<ApprovalRoute />} />
      <Route path="notifications/open/:at" element={<Navigate to="/conversations" replace />} />
      <Route path="memories" element={<Navigate to="/" replace />} />
      <Route path="skills/library" element={<Alias to="/skills" field="tab" value="templates" />} />
      <Route path="skills" element={<SkillsPage />} />
      <Route path="goals" element={<Navigate to="/jobs" replace />} />
      <Route path="hooks" element={<Navigate to="/settings/hooks" replace />} />
      <Route path="webhooks" element={<Navigate to="/settings" replace />} />
      <Route element={<SettingsLayout />}>
        <Route path="snapshots" element={<SnapshotsPage />} />
        <Route path="settings" element={<SettingsPage />}>
          <Route path="hooks" element={<HooksPage />} />
        </Route>
        <Route path="conversations" element={<ConversationsPage />} />
        <Route path="connections" element={<WorkspaceConnections />} />
        <Route path="account" element={<AccountPage />} />
        <Route path="devices" element={<DevicesPage />} />
      </Route>
      <Route path="*" element={<NotFoundPage />} />
    </Route></Route>
  </Routes></ToastProvider></AuthProvider></BrowserRouter>;
}
