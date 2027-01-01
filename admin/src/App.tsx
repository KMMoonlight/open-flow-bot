import { useLocale } from "@/i18n";
import { BrowserRouter, Navigate, Route, Routes } from "react-router-dom";
import { AuthProvider } from "@/auth";
import { ProtectedRoute, NotFoundPage } from "@/components/RouteGuards";
import { AppShell } from "@/components/AppShell";
import { ToastProvider } from "@/components/ui";
import { LoginPage } from "@/pages/Login";
import { OverviewPage } from "@/pages/Overview";
import { ModelsPage } from "@/pages/Models";
import { UsersPage } from "@/pages/Users";
import { useTheme } from "@/theme";

function AdminLogin() {
  useTheme();
  return <LoginPage admin />;
}

export function App() {
  useLocale();
  return <BrowserRouter basename="/admin"><AuthProvider><ToastProvider><Routes>
    <Route path="/login" element={<AdminLogin />} />
    <Route element={<ProtectedRoute admin />}><Route element={<AppShell />}>
      <Route index element={<OverviewPage />} />
      <Route path="users" element={<UsersPage />} />
      <Route path="models" element={<ModelsPage />} />
      <Route path="config" element={<Navigate to="/models" replace />} />
      <Route path="account" element={<Navigate to="/users" replace />} />
      {["backups", "plugins", "audit", "api-docs"].map(path =>
        <Route key={path} path={path} element={<Navigate to="/" replace />} />)}
      <Route path="*" element={<NotFoundPage />} />
    </Route></Route>
  </Routes></ToastProvider></AuthProvider></BrowserRouter>;
}
