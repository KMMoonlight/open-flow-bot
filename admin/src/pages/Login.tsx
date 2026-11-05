import { useState, type FormEvent } from "react";
import { Navigate, useNavigate } from "react-router-dom";
import { ArrowRight } from "lucide-react";
import { useAuth } from "@/auth";
import { Button, ErrorBanner, Input } from "@/components/ui";
import { errorMessage } from "@/api";
import { useDocumentTitle } from "@/hooks";

export function LoginPage({ admin = false }: { admin?: boolean }) {
  const {
    token,
    loginWithPassword,
    setPassword: savePassword,
    setup,
  } = useAuth();
  const navigate = useNavigate();
  const needsPassword = admin && (setup?.needs_password ?? false);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useDocumentTitle(needsPassword ? "初始化管理后台" : admin ? "管理员登录" : "登录");

  if (token) return <Navigate to="/" replace />;

  if (setup === null) {
    return (
      <div className="flex min-h-screen items-center justify-center bg-canvas text-[12px] text-ink-muted">
        加载中…
      </div>
    );
  }

  if (!admin && setup.needs_password) {
    return <div className="grid min-h-dvh place-items-center p-5"><div className="max-w-sm space-y-4 text-center">
      <h1 className="text-xl font-semibold">工作空间还未初始化</h1>
      <p className="text-sm text-ink-muted">请联系管理员完成设置并创建你的账号。</p>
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
      navigate("/", { replace: true });
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="flex min-h-screen items-center justify-center bg-canvas px-4 py-8">
      <div className="w-full max-w-[360px]">
        <div className="mb-3 flex items-center gap-2">
          <div className="grid h-6 w-6 grid-cols-2 gap-[2px] rounded-[6px] bg-night p-[5px]">
            <span className="rounded-[1px] bg-sticker-sky" />
            <span className="rounded-[1px] bg-sticker-pink" />
            <span className="rounded-[1px] bg-sticker-purple" />
            <span className="rounded-[1px] bg-white" />
          </div>
          <span className="text-[14px] font-semibold text-ink">Wency</span>
        </div>

        <div className="card p-4">
          <h1 className="text-[16px] font-semibold text-ink">
            {needsPassword ? "设置管理员密码" : admin ? "登录管理后台" : "登录你的工作空间"}
          </h1>
          <p className="mt-1 text-[12px] text-ink-muted">
            {needsPassword
              ? "第一次使用，设置一个账户密码。"
              : admin ? "管理用户、模型和服务器。" : "和你的 Bot 一起，把想法变成结果。"}
          </p>

          <form onSubmit={onSubmit} className="mt-3 space-y-3">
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
              <ArrowRight size={14} />
            </Button>
          </form>

          {admin && <div className="mt-4 border-t border-hairline pt-3 text-center text-xs text-ink-muted">
            <a href="/login" className="app-link">返回用户登录</a>
          </div>}
          {setup?.needs_setup ? (
            <div className="mt-3 border-t border-hairline pt-2.5 text-[11px] leading-relaxed text-ink-muted">
              还没有用户：先在服务器上运行{" "}
              <code className="code">admin user create &lt;name&gt;</code>。
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
}
