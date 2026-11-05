import { BrowserRouter, Route, Routes } from "react-router-dom";
import { AuthProvider } from "@/auth";
import { ProtectedRoute, NotFoundPage } from "@/components/RouteGuards";
import { AppShell } from "@/components/AppShell";
import { ToastProvider } from "@/components/ui";
import { LoginPage } from "@/pages/Login";
import { OverviewPage } from "@/pages/Overview";
import { AuditPage } from "@/pages/Audit";
import { ModelsPage } from "@/pages/Models";
import { ConfigPage } from "@/pages/Config";
import { UsersPage } from "@/pages/Users";
import { BackupsPage } from "@/pages/Backups";
import { PluginsPage } from "@/pages/Plugins";
import { ApiDocsPage } from "@/pages/ApiDocs";
import { AccountPage } from "@/pages/Account";


export function App() {
  return <BrowserRouter basename="/admin"><AuthProvider><ToastProvider><Routes>
    <Route path="/login" element={<LoginPage admin />} />
    <Route element={<ProtectedRoute admin />}><Route element={<AppShell />}>
      <Route index element={<OverviewPage />} />
      <Route path="users" element={<UsersPage />} />
      <Route path="backups" element={<BackupsPage />} />
      <Route path="config" element={<ConfigPage />} />
      <Route path="models" element={<ModelsPage />} />
      <Route path="plugins" element={<PluginsPage />} />
      <Route path="audit" element={<AuditPage />} />
      <Route path="account" element={<AccountPage />} />
      <Route path="api-docs" element={<ApiDocsPage />} />
      <Route path="*" element={<NotFoundPage />} />
    </Route></Route>
  </Routes></ToastProvider></AuthProvider></BrowserRouter>;
}
