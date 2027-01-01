import { tr, translateLabel, useLocale } from "@/i18n";
import { LanguagePicker } from "@/components/LanguagePicker";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { ArrowRight } from "lucide-react";
import { renderDesktop } from "@/renderDesktop";
import { OpenFlowLogo } from "@/components/BrandMark";
import { enterLogin } from "@/components/motion";
import { Button, Input } from "@/components/ui";
import { WorkspaceApp } from "@/workspace/App";
import "@/workspace/workspace.css";
import { desktop, setDesktop } from "./bridge";
import { addressKey, normalizeAddress, openExternal, serverSession } from "./native";

function Connect({ initialError }: { initialError: string }) {
  const locale = useLocale();
  useEffect(() => {
    void invoke("set_tray_locale", { locale }).catch(() => {});
  }, [locale]);
  const [editing, edit] = useState(!desktop);
  const [address, setAddress] = useState(() => localStorage.getItem(addressKey) ?? "");
  const [error, setError] = useState(initialError);
  const [busy, setBusy] = useState(false);
  const [sessionError, setSessionError] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const change = () => edit(true);
    const clearError = () => setSessionError(true);
    window.addEventListener("wency:change-server", change);
    window.addEventListener("wency:session-clear", clearError);
    return () => {
      window.removeEventListener("wency:change-server", change);
      window.removeEventListener("wency:session-clear", clearError);
    };
  }, []);
  if (!editing && desktop) return <>
    {sessionError && <div role="alert" className="flex items-center justify-center gap-2 bg-warning-wash p-2 text-sm text-warning">
      {tr("已退出登录，钥匙串中的凭证清理失败")}
      <Button onClick={() => setSessionError(false)}>{tr("关闭")}</Button>
    </div>}
    <WorkspaceApp />
  </>;

  async function connect(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      const server = normalizeAddress(address);
      const client = await serverSession(server, true);
      history.replaceState(null, "", "/");
      if (desktop && desktop.server !== server) {
        location.reload();
        return;
      }
      setDesktop(client);
      setAddress(server);
      edit(false);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
      input.current?.focus();
    } finally {
      setBusy(false);
    }
  }

  return <main data-tauri-drag-region className="grid min-h-dvh place-items-center bg-canvas px-4 py-6">
    <div ref={enterLogin} className="w-full max-w-[380px]">
      <div className="mb-4 flex items-center justify-between"><OpenFlowLogo /><LanguagePicker /></div>
      <form className="card space-y-4 p-6" onSubmit={connect}>
        <h1 className="text-page font-semibold text-ink">{tr("连接工作空间")}</h1>
        <label className="block">
          <span className="label">{tr("服务器地址")}</span>
          <Input ref={input} value={address} onChange={event => { setAddress(event.target.value); setError(""); }}
            readOnly={busy} inputMode="url" autoCapitalize="none" autoComplete="url" spellCheck={false}
            placeholder="https://openflow.example.com" autoFocus required
            aria-invalid={!!error} aria-describedby={error ? "connection-error" : undefined} />
        </label>
        {error && <p role="alert" id="connection-error" className="text-sm text-danger">{translateLabel(error)}</p>}
        <div className="flex gap-2">
          {desktop && <Button type="button" disabled={busy} onClick={() => {
            setAddress(desktop!.server); setError(""); edit(false);
          }}>{tr("取消")}</Button>}
          <Button type="submit" variant="primary" loading={busy} disabled={!address.trim()} className="flex-1">
            {busy ? tr("正在连接…") : tr("连接")}<ArrowRight size={16} strokeWidth={1.5} />
          </Button>
        </div>
      </form>
    </div>
  </main>;
}

async function start() {
  const root = document.getElementById("root")!;
  const status = document.createElement("main");
  status.className = "grid min-h-dvh place-items-center bg-canvas text-sm text-ink-muted";
  status.setAttribute("role", "status");
  status.setAttribute("data-tauri-drag-region", "");
  status.textContent = tr("正在恢复工作空间…");
  root.replaceChildren(status);
  let error = "";
  try {
    const server = localStorage.getItem(addressKey);
    if (server) setDesktop(await serverSession(normalizeAddress(server), false));
  } catch {
    error = "上次连接未恢复，请重新连接";
  }
  document.addEventListener("click", openExternal, true);
  renderDesktop(<Connect initialError={error} />);
}

void start();
