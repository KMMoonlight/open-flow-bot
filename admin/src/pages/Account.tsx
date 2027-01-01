import { tr } from "@/i18n";
import { useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { ImagePlus } from "lucide-react";
import { useAuth } from "@/auth";
import { errorMessage } from "@/api";
import { PasswordForm } from "@/components/PasswordForm";
import { useDocumentTitle } from "@/hooks";
import { Badge, Button, Card, ErrorBanner, Modal, PageHeader, useToast } from "@/components/ui";
import { AvatarPicker, UserAvatar } from "@/workspace/BotAvatar";
import { cropAvatar, readAvatar } from "./avatarImage";

function AccountAvatarEditor({ close }: { close: () => void }) {
  const { me, saveAvatar } = useAuth();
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
    if (avatar === (me?.user.avatar ?? "")) return close();
    setBusy(true);
    setError(null);
    try {
      await saveAvatar(avatar);
      toast.push(tr("头像已更新"));
      close();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal open width="max-w-sm" title={tr("更换我的头像")} onClose={() => { if (!busy) close(); }}
      footer={<>
        <Button variant="ghost" disabled={busy} onClick={close}>{tr("取消")}</Button>
        <Button variant="primary" loading={busy} disabled={reading} onClick={save}>{tr("保存头像")}</Button>
      </>}>
      <div className="account-avatar-editor max-sm:-mx-1">
        {error && <ErrorBanner message={error} />}
        <div className="flex items-center gap-4">
          {photo
            ? <img className="size-16 shrink-0 rounded-full bg-canvas object-cover" src={avatar} alt={tr("头像预览")} />
            : <UserAvatar user={{ ...me?.user, avatar }} size="lg" className="account-avatar-preview" />}
          <div className="min-w-0 space-y-2">
            <input ref={picker} hidden type="file" accept="image/jpeg,image/png,image/webp"
              aria-label={tr("选择头像图片")} onChange={event => {
                const file = event.target.files?.[0];
                event.target.value = "";
                if (file) void choose(file);
              }} />
            <Button type="button" icon={ImagePlus} disabled={busy} loading={reading}
              data-autofocus={avatar.startsWith("photo:") ? "" : undefined}
              onClick={() => picker.current?.click()} aria-describedby="avatar-formats">
              {photo ? tr("重新选择") : tr("上传图片")}
            </Button>
            <p id="avatar-formats" className="text-meta text-ink-muted">{tr("JPG、PNG、WebP · 最大 10 MB")}</p>
          </div>
        </div>
        {photo && photo.naturalWidth !== photo.naturalHeight && (
          <label className="flex items-center gap-3 text-action text-ink-secondary">
            {photo.naturalWidth > photo.naturalHeight ? tr("左右调整") : tr("上下调整")}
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

export function AccountPage() {
  const { me } = useAuth();
  const [params, setParams] = useSearchParams();
  const title = tr("账号与安全");
  useDocumentTitle(title);

  return (
    <div className="animate-fade-up">
      <PageHeader title={title} />
      <Card className="max-w-lg p-4">
        <div className="mb-4 flex flex-wrap items-center gap-2">
          <UserAvatar user={me?.user} size="md" />
          <span className="min-w-0 break-all font-semibold">{me?.user.name}</span>
          <Badge tone="blue">{me?.user.role === "admin" ? tr("管理员") : tr("普通用户")}</Badge>
          <Button className="ml-auto" size="sm" onClick={() => setParams({ avatar: "1" })}>{tr("更换头像")}</Button>
        </div>
        {params.get("avatar") === "1" && (
          <AccountAvatarEditor key={me?.user.id} close={() => setParams({}, { replace: true })} />
        )}
        <h2 className="mb-3 text-base font-semibold">{tr("修改密码")}</h2>
        <PasswordForm />
      </Card>
    </div>
  );
}
