import { BrowserRouter, Link, Navigate, Outlet, Route, Routes } from "react-router-dom";
import { AuthProvider, useAuth } from "@/auth";
import { AppShell } from "@/components/AppShell";
import { ToastProvider } from "@/components/ui";
import { LoginPage } from "@/pages/Login";
import { OverviewPage } from "@/pages/Overview";
import { BotsPage } from "@/pages/Bots";
import { ConversationsPage } from "@/pages/Conversations";
import { ConversationDetailPage } from "@/pages/ConversationDetail";
import { JobsPage } from "@/pages/Jobs";
import { MemoriesPage } from "@/pages/Memories";
import { ApprovalsPage } from "@/pages/Approvals";
import { NotificationsPage } from "@/pages/Notifications";
import { AuditPage } from "@/pages/Audit";
import { DevicesPage } from "@/pages/Devices";
import { SettingsPage } from "@/pages/Settings";
import { ModelsPage } from "@/pages/Models";
import { ConfigPage } from "@/pages/Config";
import { McpPage } from "@/pages/Mcp";
import { SkillsPage } from "@/pages/Skills";

function Splash() {
  return (
    <div className="flex min-h-screen items-center justify-center bg-canvas">
      <div className="flex items-center gap-3">
        <div className="grid h-10 w-10 grid-cols-2 gap-[3px] rounded-xl bg-night p-2">
          <span className="rounded-[2px] bg-sticker-sky" />
          <span className="rounded-[2px] bg-sticker-pink" />
          <span className="rounded-[2px] bg-sticker-purple" />
          <span className="rounded-[2px] bg-white" />
        </div>
        <div>
          <div className="text-[15px] font-bold tracking-[-0.3px] text-ink">
            Wency Console
          </div>
          <div className="text-[12px] text-ink-faint">正在连接后端…</div>
        </div>
      </div>
    </div>
  );
}

function ProtectedRoute() {
  const { token, loading } = useAuth();
  if (loading) return <Splash />;
  if (!token) return <Navigate to="/login" replace />;
  return <Outlet />;
}

function NotFoundPage() {
  return (
    <div className="flex min-h-[50vh] flex-col items-center justify-center text-center">
      <div className="text-[64px] font-bold leading-none tracking-[-2px] text-ink">
        404
      </div>
      <p className="body-sm mt-3 text-ink-muted">这个页面不存在。</p>
      <Link to="/" className="app-link mt-4 text-[13px]">
        返回总览
      </Link>
    </div>
  );
}

export function App() {
  return (
    <BrowserRouter>
      <AuthProvider>
        <ToastProvider>
          <Routes>
            <Route path="/login" element={<LoginPage />} />
            <Route element={<ProtectedRoute />}>
              <Route element={<AppShell />}>
                <Route index element={<OverviewPage />} />
                <Route path="bots" element={<BotsPage />} />
                <Route path="conversations" element={<ConversationsPage />} />
                <Route
                  path="conversations/:id"
                  element={<ConversationDetailPage />}
                />
                <Route path="jobs" element={<JobsPage />} />
                <Route path="memories" element={<MemoriesPage />} />
                <Route path="skills" element={<SkillsPage />} />
                <Route path="mcp" element={<McpPage />} />
                <Route path="approvals" element={<ApprovalsPage />} />
                <Route path="notifications" element={<NotificationsPage />} />
                <Route path="audit" element={<AuditPage />} />
                <Route path="devices" element={<DevicesPage />} />
                <Route path="config" element={<ConfigPage />} />
                <Route path="models" element={<ModelsPage />} />
                <Route path="settings" element={<SettingsPage />} />
                <Route path="*" element={<NotFoundPage />} />
              </Route>
            </Route>
          </Routes>
        </ToastProvider>
      </AuthProvider>
    </BrowserRouter>
  );
}
