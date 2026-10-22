import { useState, type FormEvent } from "react";
import { Navigate, useNavigate } from "react-router-dom";
import { ArrowRight, KeyRound, Link2 } from "lucide-react";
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
          <h1 className="text-[16px] font-semibold text-ink">登录控制台</h1>

          <div className="mt-3 grid grid-cols-2 gap-px overflow-hidden rounded border border-hairline bg-hairline">
            {(
              [
                ["pair", "配对码", Link2],
                ["token", "设备 Token", KeyRound],
              ] as const
            ).map(([value, label, Icon]) => (
              <button
                key={value}
                type="button"
                onClick={() => {
                  setMode(value);
                  setError(null);
                }}
                className={cn(
                  "flex items-center justify-center gap-1.5 px-2 py-1.5 text-[12px] font-medium transition-colors",
                  mode === value
                    ? "bg-surface text-ink"
                    : "bg-canvas text-ink-muted hover:text-ink",
                )}
              >
                <Icon size={13} />
                {label}
              </button>
            ))}
          </div>

          <form onSubmit={onSubmit} className="mt-3 space-y-3">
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
              <ArrowRight size={14} />
            </Button>
          </form>

          {setup?.needs_setup ? (
            <div className="mt-3 border-t border-hairline pt-2.5 text-[11px] leading-relaxed text-ink-muted">
              运行 <code className="code">admin user create &lt;name&gt;</code> 后，
              再运行 <code className="code">admin pair --user &lt;id&gt;</code>。
            </div>
          ) : setup?.needs_pairing ? (
            <div className="mt-3 border-t border-hairline pt-2.5 text-[11px] leading-relaxed text-ink-muted">
              运行 <code className="code">docker compose exec api admin pair</code>{" "}
              生成配对码。
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
}
