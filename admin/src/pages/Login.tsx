import { useState, type FormEvent } from "react";
import { Navigate, useNavigate } from "react-router-dom";
import { ArrowRight, KeyRound, Link2, ShieldCheck, Sparkles } from "lucide-react";
import { useAuth } from "@/auth";
import { Button, ErrorBanner, Input, cn } from "@/components/ui";
import { errorMessage } from "@/api";
import { useDocumentTitle } from "@/hooks";

type Mode = "pair" | "token";

export function LoginPage() {
  const { token, loginWithToken, pairWithCode, setup } = useAuth();
  const navigate = useNavigate();
  const [mode, setMode] = useState<Mode>("pair");
  const [code, setCode] = useState("");
  const [deviceName, setDeviceName] = useState("Admin Console");
  const [tokenValue, setTokenValue] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useDocumentTitle("登录");

  if (token) return <Navigate to="/" replace />;

  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    setError(null);
    setBusy(true);
    try {
      if (mode === "pair") await pairWithCode(code, deviceName);
      else await loginWithToken(tokenValue);
      navigate("/", { replace: true });
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="min-h-screen bg-canvas lg:grid lg:grid-cols-[1.05fr_1fr]">
      <section className="relative isolate overflow-hidden bg-night px-6 py-10 text-white sm:px-10 lg:flex lg:min-h-screen lg:flex-col lg:justify-between lg:px-14 lg:py-12">
        <div className="pointer-events-none absolute inset-0 -z-10">
          <div className="absolute -right-24 -top-24 h-80 w-80 rounded-full bg-[#3247a8] opacity-50 blur-3xl" />
          <div className="absolute -bottom-32 left-10 h-72 w-72 rounded-full bg-[#1a286e] opacity-80 blur-2xl" />
          <span className="absolute left-[12%] top-[22%] h-3 w-3 rounded-full bg-sticker-pink shadow-[0_0_22px_rgba(255,100,200,0.8)]" />
          <span className="absolute left-[22%] top-[64%] h-2 w-2 rounded-full bg-sticker-sky shadow-[0_0_16px_rgba(98,174,240,0.9)]" />
          <span className="absolute right-[18%] top-[34%] h-4 w-4 rotate-12 rounded-[4px] bg-sticker-purple opacity-90" />
          <span className="absolute right-[28%] top-[70%] h-2.5 w-2.5 rounded-full bg-sticker-orange" />
          <span className="absolute right-[10%] top-[62%] h-1.5 w-1.5 rounded-full bg-white opacity-70" />
          <span className="absolute left-[40%] top-[12%] h-1.5 w-1.5 rounded-full bg-sticker-teal" />
          <span className="absolute left-[8%] bottom-[18%] h-2 w-2 rounded-full bg-sticker-green" />
        </div>

        <div className="flex items-center gap-2.5">
          <div className="grid h-8 w-8 grid-cols-2 gap-[3px] rounded-[9px] bg-white/10 p-[7px] ring-1 ring-white/20">
            <span className="rounded-[2px] bg-sticker-sky" />
            <span className="rounded-[2px] bg-sticker-pink" />
            <span className="rounded-[2px] bg-sticker-purple" />
            <span className="rounded-[2px] bg-white" />
          </div>
          <div className="text-[15px] font-bold tracking-[-0.3px]">Wency</div>
        </div>

        <div className="mt-14 max-w-xl lg:mt-0">
          <div className="mb-4 inline-flex items-center gap-2 rounded-full border border-white/15 bg-white/10 px-3 py-1 text-[11px] font-semibold tracking-[0.08em] text-white/80">
            <Sparkles size={12} />
            AGENT OPERATIONS
          </div>
          <h1 className="display-1 text-balance">
            Quiet agents.
            <br />
            Clear control.
          </h1>
          <p className="mt-5 max-w-md text-[15px] leading-relaxed text-white/65">
            管理会话、定时任务、记忆与审批。所有运行时状态都在一个安静的控制台里。
          </p>
        </div>

        <div className="mt-12 grid gap-3 text-[13px] text-white/70 sm:grid-cols-3 lg:mt-0">
          {[
            ["Conversations", "追踪每一轮对话与工具调用"],
            ["Automations", "任务、心跳与审批队列"],
            ["Knowledge", "记忆、技能与 MCP 工具"],
          ].map(([title, detail]) => (
            <div key={title} className="rounded-lg border border-white/10 bg-white/[0.04] p-3">
              <div className="font-semibold text-white/90">{title}</div>
              <div className="mt-1 text-[12px] leading-relaxed text-white/50">{detail}</div>
            </div>
          ))}
        </div>
      </section>

      <section className="flex min-h-[60vh] items-center justify-center px-4 py-10 sm:px-8 lg:min-h-screen">
        <div className="w-full max-w-[420px]">
          <div className="mb-6">
            <h2 className="heading-2 text-ink">登录控制台</h2>
            <p className="body-sm mt-1.5 text-ink-muted">
              使用配对码换取设备 token，或直接粘贴已有 token。
            </p>
          </div>

          <div className="card p-5 shadow-soft sm:p-6">
            <div className="mb-5 grid grid-cols-2 gap-1 rounded-lg bg-canvas p-1">
              <button
                type="button"
                onClick={() => {
                  setMode("pair");
                  setError(null);
                }}
                className={cn(
                  "flex items-center justify-center gap-1.5 rounded-md px-3 py-2 text-[13px] font-medium transition-colors",
                  mode === "pair"
                    ? "bg-surface text-ink shadow-sm"
                    : "text-ink-muted hover:text-ink",
                )}
              >
                <Link2 size={14} />
                配对码
              </button>
              <button
                type="button"
                onClick={() => {
                  setMode("token");
                  setError(null);
                }}
                className={cn(
                  "flex items-center justify-center gap-1.5 rounded-md px-3 py-2 text-[13px] font-medium transition-colors",
                  mode === "token"
                    ? "bg-surface text-ink shadow-sm"
                    : "text-ink-muted hover:text-ink",
                )}
              >
                <KeyRound size={14} />
                设备 Token
              </button>
            </div>

            <form onSubmit={onSubmit} className="space-y-4">
              {mode === "pair" ? (
                <>
                  <label className="block">
                    <span className="label">配对码</span>
                    <Input
                      value={code}
                      onChange={(event) => setCode(event.target.value)}
                      placeholder="例如 7K3M-9Q2P"
                      autoComplete="one-time-code"
                      autoFocus
                      required
                    />
                    <span className="hint block">
                      在服务器运行{" "}
                      <code className="code">docker compose exec api admin pair</code>{" "}
                      生成。
                    </span>
                  </label>
                  <label className="block">
                    <span className="label">设备名称</span>
                    <Input
                      value={deviceName}
                      onChange={(event) => setDeviceName(event.target.value)}
                      placeholder="Admin Console"
                      maxLength={80}
                    />
                  </label>
                </>
              ) : (
                <label className="block">
                  <span className="label">设备 Token</span>
                  <Input
                    value={tokenValue}
                    onChange={(event) => setTokenValue(event.target.value)}
                    placeholder="粘贴 Bearer token"
                    autoComplete="current-password"
                    autoFocus
                    required
                    type="password"
                  />
                  <span className="hint block">
                    token 只保存在当前浏览器的 localStorage 中。
                  </span>
                </label>
              )}

              {error ? <ErrorBanner message={error} /> : null}

              <Button
                type="submit"
                variant="primary"
                loading={busy}
                className="w-full"
              >
                进入控制台
                <ArrowRight size={15} />
              </Button>
            </form>

            {setup?.needs_setup ? (
              <div className="mt-4 rounded-md border border-[#f3dfc7] bg-[#fff8ef] px-3 py-2.5 text-[12px] leading-relaxed text-[#7a4b16]">
                系统还没有用户。请先运行{" "}
                <code className="code">admin user create &lt;name&gt;</code>，再运行{" "}
                <code className="code">admin pair --user &lt;id&gt;</code>。
              </div>
            ) : setup?.needs_pairing ? (
              <div className="mt-4 rounded-md border border-[#f3dfc7] bg-[#fff8ef] px-3 py-2.5 text-[12px] leading-relaxed text-[#7a4b16]">
                还没有配对设备。请运行{" "}
                <code className="code">docker compose exec api admin pair</code>{" "}
                生成配对码。
              </div>
            ) : null}
          </div>

          <div className="mt-5 flex items-start gap-2 px-1 text-[12px] leading-relaxed text-ink-faint">
            <ShieldCheck size={14} className="mt-0.5 shrink-0" />
            <span>
              控制台通过同源代理访问后端。token 不会被发送到第三方服务。
            </span>
          </div>
        </div>
      </section>
    </div>
  );
}
