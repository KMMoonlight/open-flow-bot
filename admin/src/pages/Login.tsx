import { desktop } from "@/desktop/bridge";
import { useState, type FormEvent } from "react";
import { Navigate, useNavigate, useLocation } from "react-router-dom";
import { ArrowRight } from "lucide-react";
import { useAuth } from "@/auth";
import { BrandMark } from "@/components/BrandMark";
import { enterLogin } from "@/components/motion";
import { Button, ErrorBanner, Input } from "@/components/ui";
import { errorMessage, request } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import type { SetupStatus } from "@/types";

export function LoginPage({ admin = false }: { admin?: boolean }) {
  const {
    token,
    loginWithPassword,
    setPassword: savePassword,
  } = useAuth();
  const navigate = useNavigate();
  const from:unknown=useLocation().state?.next;
  const next=!admin&&typeof from==="string"&&/^\/(?:notifications(?:\/open\/[0-9]{1,12})?|(?:conversations|files\/check|projects|approvals)\/[\w-]+(?:\?[\w=%&.-]+)?)$/.test(from)?from:"/";
  const { data: setup, error: setupError, reload } = useAsync(
    (signal) => request<SetupStatus>("/v1/setup/status", { signal }), [],
  );
  const needsPassword = admin && (setup?.needs_password ?? false);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useDocumentTitle(needsPassword ? "初始化管理后台" : admin ? "管理员登录" : "登录");

  if (token) return <Navigate to={next} replace />;

  const server = !admin && desktop && <div className="mt-4 flex items-center justify-between gap-3 text-sm">
    <span className="truncate text-ink-muted" title={desktop.server}>{desktop.server}</span>
    <Button type="button" className="shrink-0" variant="ghost" disabled={busy} onClick={desktop.changeServer}>更换服务器</Button>
  </div>;

  if (setupError) {
    return <div className="grid min-h-dvh place-items-center p-6">
      {desktop ? <div className="w-full max-w-[380px]">
        <ErrorBanner message="连接服务器失败，请重试或更换服务器" onRetry={reload} />
        {server}
      </div> : <ErrorBanner message="重新连接服务以继续初始化。" onRetry={reload} />}
    </div>;
  }

  if (setup === null) {
    return (
      <div className="flex min-h-screen items-center justify-center bg-canvas text-[12px] text-ink-muted">
        加载中…
      </div>
    );
  }

  if (!admin && setup.needs_password) {
    return <div className="grid min-h-dvh place-items-center p-6"><div className="max-w-sm space-y-4 text-center">
      <h1 className="text-xl font-semibold">工作空间待初始化</h1>
      <p className="text-sm text-ink-muted">请联系管理员完成设置并创建你的账号。</p>
      {server}
    </div></div>;
  }

  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    setError(null);
    if (needsPassword && password.length < 8) {
      setError("密码至少 8 位");
      return;
    }
    if (needsPassword && password !== confirm) {
      setError("两次输入的密码不一致");
      return;
    }
    setBusy(true);
    try {
      if (needsPassword) await savePassword(password);
      else await loginWithPassword(username, password);
      navigate(next, { replace: true });
    } catch (caught) {
      setError(errorMessage(caught));
      if (needsPassword) reload();
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="flex min-h-screen items-center justify-center bg-canvas px-4 py-8">
      <div ref={enterLogin} className="w-full max-w-[380px]">
        <div className="mb-4 flex items-center gap-2">
          <BrandMark size={24} tone="ink" />
          <span className="text-[15px] font-semibold text-ink">Wency</span>
        </div>

        <div className="card p-6">
          <h1 className="text-page font-semibold text-ink">
            {needsPassword ? "设置管理员密码" : admin ? "登录管理后台" : "登录你的工作空间"}
          </h1>

          <form onSubmit={onSubmit} className="mt-6 space-y-4">
            {needsPassword ? null : (
              <label className="block">
                <span className="label">用户名</span>
                <Input
                  value={username}
                  onChange={(event) => setUsername(event.target.value)}
                  placeholder="default"
                  autoComplete="username"
                  autoFocus
                  required
                />
              </label>
            )}
            <label className="block">
              <span className="label">密码</span>
              <Input
                type="password"
                value={password}
                onChange={(event) => setPassword(event.target.value)}
                placeholder={needsPassword ? "至少 8 位" : "输入密码"}
                autoComplete={needsPassword ? "new-password" : "current-password"}
                autoFocus={needsPassword}
                required
              />
            </label>
            {needsPassword ? (
              <label className="block">
                <span className="label">确认密码</span>
                <Input
                  type="password"
                  value={confirm}
                  onChange={(event) => setConfirm(event.target.value)}
                  autoComplete="new-password"
                  required
                />
              </label>
            ) : null}

            {error ? <ErrorBanner message={error} /> : null}

            <Button
              type="submit"
              variant="primary"
              loading={busy}
              className="w-full"
            >
              {needsPassword ? "保存并进入" : "登录"}
              <ArrowRight size={16} strokeWidth={1.5} />
            </Button>
          </form>
          {server}

          {admin && <div className="mt-4 border-t border-hairline pt-3 text-center text-xs text-ink-muted">
            <a href="/login" className="app-link">返回用户登录</a>
          </div>}
          {setup?.needs_setup ? (
            <div className="mt-4 border-t border-hairline pt-3 text-[12px] leading-relaxed text-ink-muted">
              在服务器上运行以下命令创建首个用户{" "}
              <code className="code">admin user create &lt;name&gt;</code>
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
}
