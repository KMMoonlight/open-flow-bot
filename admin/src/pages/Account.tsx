import { useRef, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { useAuth } from "@/auth";
import { api, errorMessage } from "@/api";
import { useDocumentTitle } from "@/hooks";
import { Badge, Button, Card, ErrorBanner, Field, Input, PageHeader, useToast } from "@/components/ui";

export function AccountPage({ workspace = false }: { workspace?: boolean }) {
  const { token, me } = useAuth();
  const toast = useToast();
  const [current, setCurrent] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const confirmRef = useRef<HTMLInputElement>(null);
  const [mismatch, setMismatch] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const title = workspace ? "账号与安全" : "管理员账号";
  useDocumentTitle(title);

  async function save(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    setError(null);
    if (password !== confirm) {
      setMismatch(true);
      confirmRef.current?.focus();
      return;
    }
    setBusy(true);
    setMismatch(false);
    try {
      await api.post("/v1/auth/password", token!, { current, new: password });
      setCurrent(""); setPassword(""); setConfirm("");
      toast.push("密码已更新");
    } catch (caught) { setError(errorMessage(caught)); }
    finally { setBusy(false); }
  }

  return (
    <div className="animate-fade-up">
      <PageHeader title={title} />
      {workspace && <div className="mb-4 flex flex-wrap gap-2"><Link to="/settings" className="btn btn-utility">偏好设置</Link><Link to="/devices" className="btn btn-utility">登录设备</Link></div>}
      <Card className="max-w-lg p-4">
        <div className="mb-4 flex flex-wrap items-center gap-2">
          <span className="font-semibold">{me?.user.name}</span>
          <Badge tone="blue">{me?.user.role === "admin" ? "管理员" : "普通用户"}</Badge>
        </div>
        <h2 className="mb-3 text-base font-semibold">修改密码</h2>
        <form onSubmit={save} className="space-y-3">
          <Field label="当前密码"><Input type="password" disabled={busy} autoComplete="current-password" value={current} onChange={(event) => setCurrent(event.target.value)} required /></Field>
          <Field label="新密码"><Input type="password" disabled={busy} autoComplete="new-password" value={password} minLength={8} maxLength={200} onChange={event => { setMismatch(false); setPassword(event.target.value); }} required /></Field>
          <Field label="确认新密码" error={mismatch ? "请再次输入相同的密码" : undefined}><Input ref={confirmRef} type="password" disabled={busy} autoComplete="new-password" value={confirm} onChange={event => { setMismatch(false); setConfirm(event.target.value); }} required /></Field>
          {error ? <ErrorBanner message={error} /> : null}
          <Button type="submit" variant="primary" loading={busy}>更新密码</Button>
        </form>
      </Card>
    </div>
  );
}
