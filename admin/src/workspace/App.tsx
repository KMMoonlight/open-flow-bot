import { BrowserRouter, Navigate, Route, Routes, useParams } from "react-router-dom";
import { AuthProvider } from "@/auth";
import { ToastProvider } from "@/components/ui";
import { ProtectedRoute, NotFoundPage } from "@/components/RouteGuards";
import { LoginPage } from "@/pages/Login";
import { WorkspaceShell } from "./WorkspaceShell";
import { Discovery } from "./Discovery";
import { WorkspaceHome } from "./Home";
import { WorkspaceChat } from "./Chat";
import { lazy, Suspense } from "react";
import { BrowserLogins } from "./BrowserPanel";
import { OpenActivity } from "./OpenActivity";
import { ApprovalDetail } from "./ApprovalDetail";
import "./upgrade.css";
import "./progress.css";
import { WorkspaceConnections } from "./Connections";
import { ConversationsPage } from "@/pages/Conversations";
import { FileCheck } from "./FileCheck";
import { FilesPage } from "@/pages/Files";
import { ApprovalsPage } from "@/pages/Approvals";
import { NotificationsPage } from "@/pages/Notifications";

const BotsPage = lazy(() => import("@/pages/Bots").then(m => ({ default: m.BotsPage })));
const JobsPage = lazy(() => import("@/pages/Jobs").then(m => ({ default: m.JobsPage })));
const McpPage = lazy(() => import("@/pages/Mcp").then(m => ({ default: m.McpPage })));
const SecretsPage = lazy(() => import("@/pages/Secrets").then(m => ({ default: m.SecretsPage })));
const MemoriesPage = lazy(() => import("@/pages/Memories").then(m => ({ default: m.MemoriesPage })));
const SkillLibraryPage = lazy(() => import("./SkillLibrary").then(m => ({ default: m.SkillLibraryPage })));
const SkillsPage = lazy(() => import("@/pages/Skills").then(m => ({ default: m.SkillsPage })));
const GoalsPage = lazy(() => import("@/pages/Goals").then(m => ({ default: m.GoalsPage })));
const SubagentsPage = lazy(() => import("@/pages/Subagents").then(m => ({ default: m.SubagentsPage })));
const SnapshotsPage = lazy(() => import("@/pages/Snapshots").then(m => ({ default: m.SnapshotsPage })));
const SearchPage = lazy(() => import("@/pages/Search").then(m => ({ default: m.SearchPage })));
const WebhooksPage = lazy(() => import("@/pages/Webhooks").then(m => ({ default: m.WebhooksPage })));
const HooksPage = lazy(() => import("@/pages/Hooks").then(m => ({ default: m.HooksPage })));
const AccountPage = lazy(() => import("@/pages/Account").then(m => ({ default: m.AccountPage })));
const DevicesPage = lazy(() => import("@/pages/Devices").then(m => ({ default: m.DevicesPage })));
const SettingsPage = lazy(() => import("@/pages/Settings").then(m => ({ default: m.SettingsPage })));
const ReportConnections = lazy(() => import("./ReportConnections").then(m => ({ default: m.ReportConnections })));
const Reports = lazy(() => import("./Reports").then(m => ({ default: m.Reports })));
const ExecutionsPage = lazy(() => import("./Executions").then(m => ({ default: m.ExecutionsPage })));
const TeamRoom = lazy(() => import("./Teams").then(m => ({ default: m.TeamRoom })));
const Teams = lazy(() => import("./Teams").then(m => ({ default: m.Teams })));
const Receive = lazy(() => import("./Receive"));
const Projects = lazy(() => import("./Projects").then(m => ({ default: m.Projects })));
const Boards = lazy(() => import("./Boards").then(m => ({ default: m.Boards })));
const ProjectView = lazy(() => import("./Projects").then(m => ({ default: m.ProjectView })));
function ApprovalRoute(){return <ApprovalDetail id={useParams().id!}/>;}
export function WorkspaceApp() {
  return <BrowserRouter><AuthProvider><ToastProvider><Routes>
    <Route path="/login" element={<LoginPage />} />
    <Route element={<ProtectedRoute />}><Route element={<WorkspaceShell />}>
      <Route index element={<WorkspaceHome />} />
      <Route path="share" element={<Suspense fallback={<p>正在打开分享…</p>}><Receive/></Suspense>}/>
      <Route path="conversations" element={<ConversationsPage />} />
      <Route path="conversations/:id" element={<WorkspaceChat />} />
      <Route path="bots" element={<BotsPage />} />
      <Route path="teams" element={<Teams />} />
      <Route path="projects" element={<Suspense fallback={<p>正在打开项目…</p>}><Projects /></Suspense>} />
      <Route path="projects/:id" element={<Suspense fallback={<p>正在打开项目…</p>}><ProjectView /></Suspense>} />
      <Route path="teams/:id/boards" element={<Suspense fallback={<p>正在打开任务板…</p>}><Boards /></Suspense>} />
      <Route path="teams/:id" element={<TeamRoom />} />
      <Route path="jobs/reports" element={<Reports />} />
      <Route path="jobs" element={<JobsPage />} />
      <Route path="executions" element={<ExecutionsPage />} />
      <Route path="files/check/:id" element={<FileCheck />} />
      <Route path="files/deliveries" element={<Reports documents/>} />
      <Route path="files" element={<FilesPage />} />
      <Route path="connections" element={<WorkspaceConnections />}>
        <Route index element={<McpPage title="已连接服务" embedded />} />
        <Route path="browser" element={<BrowserLogins />} />
        <Route path="reports" element={<ReportConnections />} />
        <Route path="credentials" element={<SecretsPage title="我的凭证" embedded />} />
      </Route>
      <Route path="mcp" element={<Navigate to="/connections" replace />} />
      <Route path="secrets" element={<Navigate to="/connections/credentials" replace />} />
      <Route path="approvals/:id" element={<ApprovalRoute />} />
      <Route path="approvals" element={<ApprovalsPage />} />
      <Route path="notifications" element={<NotificationsPage />} />
      <Route path="notifications/open/:at" element={<OpenActivity />} />
      <Route path="memories" element={<MemoriesPage />} />
      <Route path="skills/library" element={<SkillLibraryPage />} />
      <Route path="skills" element={<SkillsPage />} />
      <Route path="goals" element={<GoalsPage />} />
      <Route path="subagents" element={<SubagentsPage />} />
      <Route path="snapshots" element={<SnapshotsPage />} />
      <Route path="search" element={<Discovery />} />
      <Route path="search/messages" element={<SearchPage />} />
      <Route path="webhooks" element={<WebhooksPage />} />
      <Route path="hooks" element={<HooksPage />} />
      <Route path="account" element={<AccountPage workspace />} />
      <Route path="devices" element={<DevicesPage />} />
      <Route path="settings" element={<SettingsPage />} />
      <Route path="*" element={<NotFoundPage />} />
    </Route></Route>
  </Routes></ToastProvider></AuthProvider></BrowserRouter>;
}
