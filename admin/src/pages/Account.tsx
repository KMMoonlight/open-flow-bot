import { useState, type FormEvent } from "react";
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
  const [error, setError] = useState<string | null>(null);
  useDocumentTitle("我的账号");

  async function save(event: FormEvent) {
    event.preventDefault();
    if (password !== confirm) { setError("两次输入的密码不一致"); return; }
    setBusy(true);
    setError(null);
    try {
      await api.post("/v1/auth/password", token!, { current, new: password });
      setCurrent(""); setPassword(""); setConfirm("");
      toast.push("密码已更新");
    } catch (caught) { setError(errorMessage(caught)); }
    finally { setBusy(false); }
  }

  return (
    <div>
      <PageHeader title="我的账号" />
      {workspace && <div className="mb-4 flex flex-wrap gap-2"><Link to="/settings" className="btn btn-secondary">偏好与审批设置</Link><Link to="/devices" className="btn btn-secondary">登录设备</Link></div>}
      <Card className="max-w-lg p-4">
        <div className="mb-4 flex flex-wrap items-center gap-2">
          <span className="font-semibold">{me?.user.name}</span>
          <Badge tone="blue">{me?.user.role === "admin" ? "管理员" : "普通用户"}</Badge>
        </div>
        <form onSubmit={save} className="space-y-3">
          <Field label="当前密码"><Input type="password" autoComplete="current-password" value={current} onChange={(event) => setCurrent(event.target.value)} required /></Field>
          <Field label="新密码"><Input type="password" autoComplete="new-password" value={password} minLength={8} maxLength={200} onChange={(event) => setPassword(event.target.value)} required /></Field>
          <Field label="确认新密码"><Input type="password" autoComplete="new-password" value={confirm} onChange={(event) => setConfirm(event.target.value)} required /></Field>
          {error ? <ErrorBanner message={error} /> : null}
          <Button type="submit" variant="primary" loading={busy}>更新密码</Button>
        </form>
      </Card>
    </div>
  );
}
