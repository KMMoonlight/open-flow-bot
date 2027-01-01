import { useRef, useState, type FormEvent } from "react";
import { useAuth } from "@/auth";
import { api, errorMessage } from "@/api";
import { Button, ErrorBanner, Field, Input, Modal, useToast } from "@/components/ui";

export function PasswordForm({ onClose }: { onClose?: () => void }) {
  const { token, me } = useAuth();
  const toast = useToast();
  const [current, setCurrent] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const confirmRef = useRef<HTMLInputElement>(null);
  const [mismatch, setMismatch] = useState(false);
  const [error, setError] = useState<string | null>(null);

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
      setCurrent("");
      setPassword("");
      setConfirm("");
      toast.push("密码已更新");
      onClose?.();
    } catch (caught) {
      const message = errorMessage(caught);
      setError(message === "current password is wrong" ? "当前密码有误，请重新输入" : message);
    } finally {
      setBusy(false);
    }
  }

  const form = (
    <form onSubmit={save} className="space-y-3">
      <Field label="当前密码">
        <Input data-autofocus={onClose ? "" : undefined} type="password" disabled={busy} autoComplete="current-password"
          value={current} onChange={event => setCurrent(event.target.value)} required />
      </Field>
      <Field label="新密码">
        <Input type="password" disabled={busy} autoComplete="new-password" value={password} minLength={8} maxLength={200}
          onChange={event => { setMismatch(false); setPassword(event.target.value); }} required />
      </Field>
      <Field label="确认新密码" error={mismatch ? "请再次输入相同的密码" : undefined}>
        <Input ref={confirmRef} type="password" disabled={busy} autoComplete="new-password" value={confirm}
          onChange={event => { setMismatch(false); setConfirm(event.target.value); }} required />
      </Field>
      {error ? <ErrorBanner message={error} /> : null}
      <Button type="submit" variant="primary" loading={busy}>更新密码</Button>
    </form>
  );

  if (!onClose) return form;
  return (
    <Modal open width="max-w-md" title={`修改 ${me?.user.name} 的密码`} onClose={() => { if (!busy) onClose(); }}>
      {form}
    </Modal>
  );
}
