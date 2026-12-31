import { useRef, useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { ImagePlus } from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage } from "@/api";
import { useDocumentTitle } from "@/hooks";
import { Badge, Button, Card, ErrorBanner, Field, Input, Modal, PageHeader, useToast } from "@/components/ui";
import { AvatarPicker, UserAvatar } from "@/workspace/BotAvatar";
import { cropAvatar, readAvatar } from "./avatarImage";

function AccountAvatarEditor({ close }: { close: () => void }) {
  const { token, me, refresh } = useAuth();
  const toast = useToast();
  const [avatar, setAvatar] = useState(me?.user.avatar ?? "");
  const picker = useRef<HTMLInputElement>(null);
  const [photo, setPhoto] = useState<HTMLImageElement | null>(null);
  const [position, setPosition] = useState(50);
  const [reading, setReading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function choose(file: File) {
    setError(null);
    setReading(true);
    try {
      const image = await readAvatar(file);
      setAvatar(cropAvatar(image, 50));
      setPhoto(image);
      setPosition(50);
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setReading(false);
    }
  }

  async function save() {
    if (busy || reading) return;
    if (avatar === me?.user.avatar) return close();
    setBusy(true);
    setError(null);
    try {
      await api.put("/v1/settings", token!, { values: { user_avatar: avatar } });
      await refresh();
      toast.push("头像已更新");
      close();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal open width="max-w-sm" title="更换我的头像" onClose={() => { if (!busy) close(); }}
      footer={<>
        <Button variant="ghost" disabled={busy} onClick={close}>取消</Button>
        <Button variant="primary" loading={busy} disabled={reading} onClick={save}>保存头像</Button>
      </>}>
      <div className="account-avatar-editor max-sm:-mx-1">
        {error && <ErrorBanner message={error} />}
        <div className="flex items-center gap-4">
          {photo
            ? <img className="size-16 shrink-0 rounded-full bg-canvas object-cover" src={avatar} alt="头像预览" />
            : <UserAvatar user={{ ...me?.user, avatar }} size="lg" className="account-avatar-preview" />}
          <div className="min-w-0 space-y-2">
            <input ref={picker} hidden type="file" accept="image/jpeg,image/png,image/webp"
              aria-label="选择头像图片" onChange={event => {
                const file = event.target.files?.[0];
                event.target.value = "";
                if (file) void choose(file);
              }} />
            <Button type="button" icon={ImagePlus} disabled={busy} loading={reading}
              data-autofocus={avatar.startsWith("photo:") ? "" : undefined}
              onClick={() => picker.current?.click()} aria-describedby="avatar-formats">
              {photo ? "重新选择" : "上传图片"}
            </Button>
            <p id="avatar-formats" className="text-meta text-ink-muted">JPG、PNG、WebP · 最大 10 MB</p>
          </div>
        </div>
        {photo && photo.naturalWidth !== photo.naturalHeight && (
          <label className="flex items-center gap-3 text-action text-ink-secondary">
            {photo.naturalWidth > photo.naturalHeight ? "左右调整" : "上下调整"}
            <input type="range" min="0" max="100" value={position} disabled={busy || reading}
              className="h-11 min-w-0 flex-1 cursor-pointer accent-[var(--color-primary)]"
              onChange={event => {
                const next = event.target.valueAsNumber;
                setPosition(next);
                setAvatar(cropAvatar(photo, next));
              }} />
          </label>
        )}
        <fieldset disabled={busy || reading}>
          <AvatarPicker kind="user" value={avatar} onChange={value => {
            setError(null);
            setPhoto(null);
            setAvatar(value);
          }} />
        </fieldset>
      </div>
    </Modal>
  );
}

export function AccountPage({ workspace = false }: { workspace?: boolean }) {
  const { token, me } = useAuth();
  const [params, setParams] = useSearchParams();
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
          {workspace && <UserAvatar user={me?.user} size="md" />}
          <span className="min-w-0 break-all font-semibold">{me?.user.name}</span>
          <Badge tone="blue">{me?.user.role === "admin" ? "管理员" : "普通用户"}</Badge>
          {workspace && <Button className="ml-auto" size="sm" onClick={() => setParams({ avatar: "1" })}>更换头像</Button>}
        </div>
        {workspace && params.get("avatar") === "1" && (
          <AccountAvatarEditor close={() => setParams({}, { replace: true })} />
        )}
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
