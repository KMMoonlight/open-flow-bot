import { getLocale, tr } from "@/i18n";
import { UserSections } from "@/components/AdminSections";
import { animateList } from "@/components/listMotion";
import { useState } from "react";
import type { UserList } from "@/api-types/UserList";
import type { UserListEntry } from "@/api-types/UserListEntry";
import type { UserQuota } from "@/api-types/UserQuota";
import type { UserUpdated } from "@/api-types/UserUpdated";
import { RefreshCw, UserPlus, Users } from "lucide-react";
import { useAuth } from "@/auth";
import { PasswordForm } from "@/components/PasswordForm";
import { UserAvatar } from "@/workspace/BotAvatar";
import { api, errorMessage, formatBytes, formatDate, formatTokenCount, formatUsd } from "@/api";
import { useAsync } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
  Select,
  useToast,
} from "@/components/ui";

const exactCost = new Intl.NumberFormat("en-US", {
  style: "currency",
  currency: "USD",
  minimumFractionDigits: 2,
  maximumFractionDigits: 6,
});

export function UsersPage() {
  return <UserSections><UsersList /></UserSections>;
}

function UsersList() {
  const { token: authToken, me } = useAuth();
  const token = authToken!;
  const gateway = me?.capabilities?.includes("gateway_only");
  const toast = useToast();

  const users = useAsync(
    signal => api.get<UserList>("/v1/users", token, undefined, signal),
    [token],
  );

  const [creating, setCreating] = useState(false);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [passwordTarget, setPasswordTarget] = useState<UserListEntry | null>(null);
  const [quotaTarget, setQuotaTarget] = useState<UserListEntry | null>(null);
  const changingOwnPassword = passwordTarget !== null && passwordTarget.id === me?.user.id;
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [roleError, setRoleError] = useState<string | null>(null);
  const [roleTarget, setRoleTarget] = useState<UserListEntry | null>(null);
  const [disableTarget, setDisableTarget] = useState<UserListEntry | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<UserListEntry | null>(null);

  async function createUser() {
    setBusy(true);
    setFormError(null);
    try {
      await api.post("/v1/users", token, {
        name: name.trim(),
        email: email.trim() || null,
        password,
      });
      toast.push(tr("用户已创建"));
      setCreating(false);
      setName("");
      setEmail("");
      setPassword("");
      users.reload();
    } catch (error) {
      setFormError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  async function patchUser(user: UserListEntry, body: { role: string } | { disabled: false }) {
    if (busy || user.id === me?.user.id) return;
    setRoleError(null);
    setBusy(true);
    try {
      const { user: updated } = await api.patch<UserUpdated>(`/v1/users/${user.id}`, token, body);
      setRoleTarget(null);
      users.reload();
      toast.push("role" in body
        ? tr("{0} 的角色已更新为{1}", updated.name, updated.role === "admin" ? tr("管理员") : tr("普通用户"))
        : tr("{0} 已启用", updated.name));
    } catch (error) {
      if ("role" in body) setRoleError(errorMessage(error));
      else toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function resetPassword() {
    if (!passwordTarget || changingOwnPassword || busy) return;
    setBusy(true);
    setFormError(null);
    try {
      await api.patch(`/v1/users/${passwordTarget.id}`, token, { password });
      setPasswordTarget(null);
      setPassword("");
      users.reload();
      toast.push(tr("密码已重置，用户需重新登录"));
    } catch (error) { setFormError(errorMessage(error)); }
    finally { setBusy(false); }
  }

  async function disable(user: UserListEntry) {
    setBusy(true);
    try {
      const {changes}=await api.patch<UserUpdated>(`/v1/users/${user.id}`, token, { disabled: true });
      setDisableTarget(null);
      users.reload();
      const revoked = tr("账号已停用，已撤销 {0} 台设备", changes.revoked_devices ?? 0);
      const execution = changes.execution_pending
        ? tr("执行器恢复连接后将继续清理。")
        : tr("已停止 {0} 组进程。", changes.stopped_processes ?? 0);
      toast.push(gateway ? revoked : tr("{0}，取消 {1} 个任务。{2}", revoked, changes.cancelled_turns ?? 0, execution));
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function remove(user: UserListEntry) {
    setBusy(true);
    try {
      await api.delete(`/v1/users/${user.id}`, token, { confirm: "delete" });
      setDeleteTarget(null);
      users.reload();
      toast.push(tr("用户已删除"));
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  const rows = users.data?.users ?? [];
  const costLabel = gateway ? tr("累计已结算费用") : tr("累计估算费用");

  return (
    <div>
      <div className="mb-3 flex items-center gap-2">
        <span className="mr-auto text-[13px] text-ink-muted">{users.data && tr("共 {0} 位用户", rows.length)}</span>
        <Button
          variant="utility"
          icon={RefreshCw}
          onClick={users.reload}
          loading={users.loading}
        >
          {tr("刷新")}
        </Button>
        <Button
          variant="primary"
          icon={UserPlus}
          onClick={() => {
            setFormError(null);
            setPassword("");
            setCreating(true);
          }}
        >
          {tr("新建用户")}
        </Button>
      </div>

      {users.error ? (
        <ErrorBanner message={users.error} onRetry={users.reload} />
      ) : (
        <Card className="overflow-hidden">
          {users.loading && !users.data ? (
            <LoadingRows rows={4} columns={8} />
          ) : !rows.length ? (
            <EmptyState icon={Users} title={tr("创建第一位用户")} />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell table-fixed [&_td]:px-2 [&_th]:px-2 [&_th:first-child]:pl-4 [&_th:last-child]:pr-4">
                <thead>
                  <tr>
                    <th>{tr("用户")}</th>
                    <th className="w-[72px] [&:lang(en)]:w-16">{tr("角色")}</th>
                    <th className="w-24 [&:lang(en)]:w-[88px]">{tr("状态")}</th>
                    <th className="w-28 text-right [&:lang(en)]:w-24">{tr("累计 Token 用量")}</th>
                    <th className="w-28 text-right [&:lang(en)]:w-[104px]">{costLabel}</th>
                    <th className="w-[88px] text-right [&:lang(en)]:w-20">{tr("文件占用")}</th>
                    <th className="w-28 text-right [&:lang(en)]:w-[132px]">{tr("创建时间")}</th>
                    <th className="w-[296px] text-right [&:lang(en)]:w-[364px]">{tr("操作")}</th>
                  </tr>
                </thead>
                <tbody ref={animateList}>
                  {rows.map((user) => {
                    const self = user.id === me?.user?.id;
                    const disabled = Boolean(user.disabled_at);
                    const isAdmin = user.role === "admin";
                    const tokens = user.tokens?.toLocaleString(getLocale());
                    const cost = user.cost_usd == null ? "—" : exactCost.format(user.cost_usd);
                    return (
                      <tr key={user.id}>
                        <td data-label={tr("用户")}>
                          <div className="flex items-center gap-2 pl-2">
                            <UserAvatar user={self ? me?.user : user} size="md" />
                            <div className="min-w-0">
                              <div className="flex items-center gap-2 font-medium text-ink">
                                <span className="truncate" title={user.name}>{user.name}</span>
                                {self ? <span className="shrink-0 text-[12px] font-normal text-ink-muted">{tr("当前用户")}</span> : null}
                              </div>
                              {user.email ? (
                                <div className="truncate font-mono text-[12px] text-ink-faint" title={user.email}>
                                  {user.email}
                                </div>
                              ) : null}
                            </div>
                          </div>
                        </td>
                        <td data-label={tr("角色")}>
                          {isAdmin ? tr("管理员") : tr("普通用户")}
                        </td>
                        <td data-label={tr("状态")}>
                          <div className="flex flex-wrap items-center gap-2">
                            {disabled ? (
                              <Badge tone="red" dot="var(--color-danger)">{tr("已禁用")}</Badge>
                            ) : !user.has_password ? (
                              <Badge tone="orange" className="px-1">{tr("待设置密码")}</Badge>
                            ) : (
                              <Badge tone="green" dot="var(--color-positive)">{tr("活跃")}</Badge>
                            )}
                          </div>
                        </td>
                        <td data-label={tr("累计 Token 用量")} className="text-right font-mono tabular-nums" title={tokens} aria-label={tokens}>
                          {formatTokenCount(user.tokens)}
                        </td>
                        <td data-label={costLabel} className="text-right font-mono tabular-nums" title={cost}>
                          {user.cost_usd < 0.01 ? cost : formatUsd(user.cost_usd)}
                        </td>
                        <td data-label={tr("文件占用")} className="text-right font-mono tabular-nums"
                          title={user.files_bytes == null ? undefined : user.files_bytes.toLocaleString(getLocale()) + " B"}>
                          {formatBytes(user.files_bytes)}
                        </td>
                        <td data-label={tr("创建时间")} className="whitespace-nowrap text-right text-[12px] text-ink-faint tabular-nums">
                          {formatDate(user.created_at)}
                        </td>
                        <td>
                          <div className="flex flex-wrap items-center justify-end [&_button]:px-1.5 [&:lang(en)_button]:px-1">
                            <Button
                              variant="ghost"
                              size="sm"
                              disabled={busy || users.loading || !user.quota || !users.data?.default_quota}
                              aria-label={tr("设置 {0} 的配额", user.name)}
                              onClick={() => setQuotaTarget(user)}
                            >
                              {tr("配额")}
                            </Button>
                            <Button
                              variant="ghost"
                              size="sm"
                              disabled={busy || users.loading}
                              onClick={() => { setPasswordTarget(user); setPassword(""); setFormError(null); }}
                            >
                              {self ? tr("修改密码") : tr("设置密码")}
                            </Button>
                            {!self && <>
                              <Button
                                variant="ghost"
                                size="sm"
                                disabled={busy || users.loading}
                                onClick={() => { setRoleError(null); setRoleTarget(user); }}
                                aria-label={tr("更改 {0} 的角色", user.name)}
                              >
                                {tr("更改角色")}
                              </Button>
                              <Button
                                variant="ghost"
                                size="sm"
                                disabled={busy || users.loading}
                                onClick={() => {
                                  if (disabled) {
                                    void patchUser(user, { disabled: false });
                                  } else {
                                    setDisableTarget(user);
                                  }
                                }}
                                title={disabled ? tr("启用用户") : tr("禁用用户")}
                              >
                                {disabled ? tr("启用") : tr("禁用")}
                              </Button>
                              <Button
                                variant="ghost"
                                size="sm"
                                disabled={busy || users.loading}
                                onClick={() => setDeleteTarget(user)}
                                className="text-danger hover:bg-danger-wash hover:text-danger"
                                title={tr("删除用户")}
                              >
                                {tr("删除")}
                              </Button>
                            </>}
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      )}

      {quotaTarget && users.data && (
        <UserQuotaDialog user={quotaTarget} defaults={users.data.default_quota}
          onClose={() => setQuotaTarget(null)} onSaved={() => {
            setQuotaTarget(null);
            users.reload();
            toast.push(tr("{0} 的配额已生效", quotaTarget.name));
          }} />
      )}

      <Modal
        open={creating}
        onClose={() => { setCreating(false); setPassword(""); }}
        title={tr("新建用户")}
        footer={
          <>
            <Button variant="ghost" onClick={() => { setCreating(false); setPassword(""); }}>
              {tr("取消")}
            </Button>
            <Button
              variant="primary"
              onClick={createUser}
              loading={busy}
              disabled={!name.trim() || password.length < 8}
            >
              {tr("创建")}
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <Field label={tr("名称")}>
            <Input
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder={tr("例如：张三")}
              maxLength={100}
            />
          </Field>
          <Field label={tr("邮箱（可选）")}>
            <Input
              value={email}
              onChange={(event) => setEmail(event.target.value)}
              placeholder="zhangsan@example.com"
            />
          </Field>
          <Field label={tr("登录密码")}>
            <Input type="password" value={password} minLength={8} maxLength={200} autoComplete="new-password"
              onChange={(event) => setPassword(event.target.value)} placeholder={tr("至少 8 位")} required />
          </Field>
          {formError ? (
            <p className="text-[12px] text-danger">{formError}</p>
          ) : null}
        </div>
      </Modal>

      {changingOwnPassword && <PasswordForm onClose={() => setPasswordTarget(null)} />}
      <Modal open={!!passwordTarget && !changingOwnPassword} onClose={() => { if (!busy) { setPasswordTarget(null); setPassword(""); } }}
        title={tr("设置 {0} 的密码", passwordTarget?.name ?? "")}
        footer={<Button variant="primary" onClick={resetPassword} loading={busy} disabled={password.length < 8}>{tr("保存密码")}</Button>}>
        <div className="space-y-3">
          <Field label={tr("新密码")}><Input type="password" value={password} onChange={(event) => setPassword(event.target.value)}
            minLength={8} maxLength={200} autoComplete="new-password" placeholder={tr("至少 8 位")} /></Field>
          <p className="text-[12px] text-ink-muted">{tr("保存后会退出该用户的所有已登录设备。")}</p>
          {formError && <ErrorBanner message={formError} />}
        </div>
      </Modal>

      <ConfirmDialog
        open={Boolean(roleTarget)}
        onClose={() => { if (!busy) setRoleTarget(null); }}
        onConfirm={() => roleTarget && patchUser(roleTarget, { role: roleTarget.role === "admin" ? "user" : "admin" })}
        title={tr("更改角色")}
        message={roleTarget && <>
          <strong className="break-all text-ink">{roleTarget.name}</strong>
          <p className="my-2 font-medium text-ink">{roleTarget.role === "admin" ? tr("管理员 → 普通用户") : tr("普通用户 → 管理员")}</p>
          {roleTarget.role === "admin" ? tr("更改后保留工作空间访问权限，收回管理后台权限。") : tr("更改后可查看全站用量，管理用户、用量限制和模型服务。")}
          {roleError && <ErrorBanner message={roleError} />}
        </>}
        confirmLabel={roleTarget?.role === "admin" ? tr("改为普通用户") : tr("设为管理员")}
        loading={busy}
      />

      <ConfirmDialog
        open={Boolean(disableTarget)}
        onClose={() => setDisableTarget(null)}
        onConfirm={() => disableTarget && disable(disableTarget)}
        title={tr("停用用户")}
        message={
          <>
            {tr("用户 ")}
            <strong className="font-semibold text-ink">
              {disableTarget?.name}
            </strong>{" "}
            {tr("的 API 访问将暂停，所有设备 token 将立即撤销。")}
          </>
        }
        confirmLabel={tr("禁用")}
        danger
        loading={busy}
      />

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={() => deleteTarget && remove(deleteTarget)}
        title={tr("删除用户")}
        message={
          <>
            {tr("用户 ")}
            <strong className="font-semibold text-ink">
              {deleteTarget?.name}
            </strong>{" "}
            {gateway ? tr(" 的账号和网关上的个人数据将被永久删除。本机工作区保留在原设备上。") : tr(" 及其助手、会话和文件等数据将被永久删除。")}
          </>
        }
        confirmLabel={tr("永久删除")}
        danger
        loading={busy}
      />
    </div>
  );
}

const storageUnits = [
  { label: "TB", bytes: 1024 ** 4 },
  { label: "GB", bytes: 1024 ** 3 },
  { label: "MB", bytes: 1024 ** 2 },
  { label: "KB", bytes: 1024 },
  { get label() { return tr("字节"); }, bytes: 1 },
];

function UserQuotaDialog({ user, defaults, onClose, onSaved }: {
  user: UserListEntry;
  defaults: UserQuota;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { token, me } = useAuth();
  const gateway = me?.capabilities?.includes("gateway_only");
  const { concurrency, storage_bytes: bytes } = user.quota;
  const [unit, setUnit] = useState(() => bytes
    ? storageUnits.find(item => bytes % item.bytes === 0)!.bytes
    : 1024 ** 2);
  const [limit, setLimit] = useState(concurrency?.toString() ?? "");
  const [size, setSize] = useState(bytes == null ? "" : String(bytes / unit));
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const quota: UserQuota = {
    concurrency: limit === "" ? null : Number(limit),
    storage_bytes: size === "" ? null : Number(size) * unit,
  };
  const changed = quota.concurrency !== concurrency || quota.storage_bytes !== bytes;
  const storageDefault = defaults.storage_bytes ? formatBytes(defaults.storage_bytes) : tr("不限");
  const close = () => { if (!pending) onClose(); };

  async function save() {
    if (pending || !changed) return;
    setPending(true);
    setError(null);
    try {
      const { changes } = await api.patch<UserUpdated>(`/v1/users/${user.id}`, token!, { quota });
      if (!changes.quota) throw new Error(tr("请升级 API 后再保存个人配额"));
      onSaved();
    } catch (e) {
      setError(errorMessage(e));
      setPending(false);
    }
  }

  return (
    <Modal open onClose={close} title={tr("设置 {0} 的配额", user.name)} width="max-w-md" footer={<>
      <Button variant="ghost" className="mr-auto" disabled={pending || (!limit && !size)}
        onClick={() => { setLimit(""); setSize(""); setError(null); }}>{tr("恢复默认")}</Button>
      <Button variant="utility" onClick={close} disabled={pending}>{tr("取消")}</Button>
      <Button variant="primary" type="submit" form="user-quota" loading={pending} disabled={!changed}>{tr("保存配额")}</Button>
    </>}>
      <form id="user-quota" className="space-y-4" onSubmit={event => { event.preventDefault(); void save(); }}>
        <p className="text-[13px] text-ink-muted">{tr("保存后仅对该用户生效。留空的项目沿用系统默认值。")}</p>
        <div>
          <Field label={gateway ? tr("并发推理请求上限") : tr("并发对话轮次上限")}>
            <Input data-autofocus type="number" min={1} max={64} step={1} value={limit} disabled={pending}
              placeholder={tr("默认 {0}", defaults.concurrency || tr("不限"))} aria-describedby="concurrency-help"
              onChange={event => setLimit(event.target.value)} />
          </Field>
          <p id="concurrency-help" className="mt-1 text-meta text-ink-muted">
            {gateway ? tr("填写 1 到 64 的整数。所有设备共用此上限，单台设备最多并发 4 个请求。") : tr("填写 1 到 64 的整数。调低上限后，已开始的对话会继续。")}
          </p>
        </div>
        <div>
          <div className="flex gap-3">
            <Field label={tr("文件存储上限")} className="min-w-0 flex-1">
              <Input type="number" min={0} max={Math.floor(1e15 / unit)} step={1} value={size} disabled={pending}
                placeholder={tr("默认 {0}", storageDefault)} aria-describedby="storage-help"
                onChange={event => setSize(event.target.value)} />
            </Field>
            <Field label={tr("单位")} className="w-24">
              <Select value={unit} disabled={pending} onChange={event => setUnit(Number(event.target.value))}>
                {storageUnits.map(item => <option key={item.label} value={item.bytes}>{item.label}</option>)}
              </Select>
            </Field>
          </div>
          <p id="storage-help" className="mt-1 text-meta text-ink-muted">
            {tr("已用 {0}。填 0 表示不限。达到上限后保留已有文件，暂停新增文件。", formatBytes(user.files_bytes))}
          </p>
        </div>
        {error && <ErrorBanner message={error} />}
      </form>
    </Modal>
  );
}
