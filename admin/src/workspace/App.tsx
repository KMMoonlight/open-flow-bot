import { BrowserRouter, Navigate, Route, Routes } from "react-router-dom";
import { AuthProvider } from "@/auth";
import { ToastProvider } from "@/components/ui";
import { ProtectedRoute, NotFoundPage } from "@/components/RouteGuards";
import { LoginPage } from "@/pages/Login";
import { WorkspaceShell } from "./WorkspaceShell";
import { WorkspaceHome } from "./Home";
import { WorkspaceChat } from "./Chat";
import { WorkspaceConnections } from "./Connections";
import { BotsPage } from "@/pages/Bots";
import { ConversationsPage } from "@/pages/Conversations";
import { JobsPage } from "@/pages/Jobs";
import { FilesPage } from "@/pages/Files";
import { McpPage } from "@/pages/Mcp";
import { SecretsPage } from "@/pages/Secrets";
import { ApprovalsPage } from "@/pages/Approvals";
import { NotificationsPage } from "@/pages/Notifications";
import { MemoriesPage } from "@/pages/Memories";
import { SkillsPage } from "@/pages/Skills";
import { GoalsPage } from "@/pages/Goals";
import { SubagentsPage } from "@/pages/Subagents";
import { SnapshotsPage } from "@/pages/Snapshots";
import { SearchPage } from "@/pages/Search";
import { WebhooksPage } from "@/pages/Webhooks";
import { HooksPage } from "@/pages/Hooks";
import { AccountPage } from "@/pages/Account";
import { DevicesPage } from "@/pages/Devices";
import { SettingsPage } from "@/pages/Settings";

export function WorkspaceApp() {
  return <BrowserRouter><AuthProvider><ToastProvider><Routes>
    <Route path="/login" element={<LoginPage />} />
    <Route element={<ProtectedRoute />}><Route element={<WorkspaceShell />}>
      <Route index element={<WorkspaceHome />} />
      <Route path="conversations" element={<ConversationsPage />} />
      <Route path="conversations/:id" element={<WorkspaceChat />} />
      <Route path="bots" element={<BotsPage />} />
      <Route path="jobs" element={<JobsPage />} />
      <Route path="files" element={<FilesPage />} />
      <Route path="connections" element={<WorkspaceConnections />}>
        <Route index element={<McpPage title="已连接服务" embedded />} />
        <Route path="credentials" element={<SecretsPage title="我的凭证" embedded />} />
      </Route>
      <Route path="mcp" element={<Navigate to="/connections" replace />} />
      <Route path="secrets" element={<Navigate to="/connections/credentials" replace />} />
      <Route path="approvals" element={<ApprovalsPage />} />
      <Route path="notifications" element={<NotificationsPage />} />
      <Route path="memories" element={<MemoriesPage />} />
      <Route path="skills" element={<SkillsPage />} />
      <Route path="goals" element={<GoalsPage />} />
      <Route path="subagents" element={<SubagentsPage />} />
      <Route path="snapshots" element={<SnapshotsPage />} />
      <Route path="search" element={<SearchPage />} />
      <Route path="webhooks" element={<WebhooksPage />} />
      <Route path="hooks" element={<HooksPage />} />
      <Route path="account" element={<AccountPage workspace />} />
      <Route path="devices" element={<DevicesPage />} />
      <Route path="settings" element={<SettingsPage />} />
      <Route path="*" element={<NotFoundPage />} />
    </Route></Route>
  </Routes></ToastProvider></AuthProvider></BrowserRouter>;
}
