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
      toast.push("用户已创建");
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
        ? `${updated.name} 的角色已更新为${updated.role === "admin" ? "管理员" : "普通用户"}`
        : `${updated.name} 已启用`);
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
      toast.push("密码已重置，用户需重新登录");
    } catch (error) { setFormError(errorMessage(error)); }
    finally { setBusy(false); }
  }

  async function disable(user: UserListEntry) {
    setBusy(true);
    try {
      const {changes}=await api.patch<UserUpdated>(`/v1/users/${user.id}`, token, { disabled: true });
      setDisableTarget(null);
      users.reload();
      const revoked = `账号已停用，已撤销 ${changes.revoked_devices ?? 0} 台设备`;
      const execution = changes.execution_pending
        ? "执行器恢复连接后将继续清理。"
        : `已停止 ${changes.stopped_processes ?? 0} 组进程。`;
      toast.push(gateway ? revoked : `${revoked}，取消 ${changes.cancelled_turns ?? 0} 个任务。${execution}`);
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
      toast.push("用户已删除");
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  const rows = users.data?.users ?? [];
  const costLabel = gateway ? "累计已结算费用" : "累计估算费用";

  return (
    <div>
      <div className="mb-3 flex items-center gap-2">
        <span className="mr-auto text-[13px] text-ink-muted">{users.data && `共 ${rows.length} 位用户`}</span>
        <Button
          variant="utility"
          icon={RefreshCw}
          onClick={users.reload}
          loading={users.loading}
        >
          刷新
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
          新建用户
        </Button>
      </div>

      {users.error ? (
        <ErrorBanner message={users.error} onRetry={users.reload} />
      ) : (
        <Card className="overflow-hidden">
          {users.loading && !users.data ? (
            <LoadingRows rows={4} columns={8} />
          ) : !rows.length ? (
            <EmptyState icon={Users} title="创建第一位用户" />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell table-fixed [&_td]:px-2 [&_th]:px-2 [&_th:first-child]:pl-4 [&_th:last-child]:pr-4">
                <thead>
                  <tr>
                    <th>用户</th>
                    <th className="w-[72px]">角色</th>
                    <th className="w-24">状态</th>
                    <th className="w-28 text-right">累计 Token 用量</th>
                    <th className="w-28 text-right">{costLabel}</th>
                    <th className="w-[88px] text-right">文件占用</th>
                    <th className="w-28 text-right">创建时间</th>
                    <th className="w-[296px] text-right">操作</th>
                  </tr>
                </thead>
                <tbody ref={animateList}>
                  {rows.map((user) => {
                    const self = user.id === me?.user?.id;
                    const disabled = Boolean(user.disabled_at);
                    const isAdmin = user.role === "admin";
                    const tokens = user.tokens?.toLocaleString("zh-CN");
                    const cost = user.cost_usd == null ? "—" : exactCost.format(user.cost_usd);
                    return (
                      <tr key={user.id}>
                        <td data-label="用户">
                          <div className="flex items-center gap-2 pl-2">
                            <UserAvatar user={user} size="md" />
                            <div className="min-w-0">
                              <div className="flex items-center gap-2 font-medium text-ink">
                                <span className="truncate" title={user.name}>{user.name}</span>
                                {self ? <span className="shrink-0 text-[12px] font-normal text-ink-muted">当前用户</span> : null}
                              </div>
                              {user.email ? (
                                <div className="truncate font-mono text-[12px] text-ink-faint" title={user.email}>
                                  {user.email}
                                </div>
                              ) : null}
                            </div>
                          </div>
                        </td>
                        <td data-label="角色">
                          {isAdmin ? "管理员" : "普通用户"}
                        </td>
                        <td data-label="状态">
                          <div className="flex flex-wrap items-center gap-2">
                            {disabled ? (
                              <Badge tone="red" dot="var(--color-danger)">已禁用</Badge>
                            ) : !user.has_password ? (
                              <Badge tone="orange" className="px-1">待设置密码</Badge>
                            ) : (
                              <Badge tone="green" dot="var(--color-positive)">活跃</Badge>
                            )}
                          </div>
                        </td>
                        <td data-label="累计 Token 用量" className="text-right font-mono tabular-nums" title={tokens} aria-label={tokens}>
                          {formatTokenCount(user.tokens)}
                        </td>
                        <td data-label={costLabel} className="text-right font-mono tabular-nums" title={cost}>
                          {user.cost_usd < 0.01 ? cost : formatUsd(user.cost_usd)}
                        </td>
                        <td data-label="文件占用" className="text-right font-mono tabular-nums"
                          title={user.files_bytes == null ? undefined : user.files_bytes.toLocaleString("zh-CN") + " B"}>
                          {formatBytes(user.files_bytes)}
                        </td>
                        <td data-label="创建时间" className="whitespace-nowrap text-right text-[12px] text-ink-faint tabular-nums">
                          {formatDate(user.created_at)}
                        </td>
                        <td>
                          <div className="flex items-center justify-end [&_button]:px-1.5">
                            <Button
                              variant="ghost"
                              size="sm"
                              disabled={busy || users.loading || !user.quota || !users.data?.default_quota}
                              aria-label={`设置 ${user.name} 的配额`}
                              onClick={() => setQuotaTarget(user)}
                            >
                              配额
                            </Button>
                            <Button
                              variant="ghost"
                              size="sm"
                              disabled={busy || users.loading}
                              onClick={() => { setPasswordTarget(user); setPassword(""); setFormError(null); }}
                            >
                              {self ? "修改密码" : "设置密码"}
                            </Button>
                            {!self && <>
                              <Button
                                variant="ghost"
                                size="sm"
                                disabled={busy || users.loading}
                                onClick={() => { setRoleError(null); setRoleTarget(user); }}
                                aria-label={`更改 ${user.name} 的角色`}
                              >
                                更改角色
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
                                title={disabled ? "启用用户" : "禁用用户"}
                              >
                                {disabled ? "启用" : "禁用"}
                              </Button>
                              <Button
                                variant="ghost"
                                size="sm"
                                disabled={busy || users.loading}
                                onClick={() => setDeleteTarget(user)}
                                className="text-danger hover:bg-danger-wash hover:text-danger"
                                title="删除用户"
                              >
                                删除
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
            toast.push(`${quotaTarget.name} 的配额已生效`);
          }} />
      )}

      <Modal
        open={creating}
        onClose={() => { setCreating(false); setPassword(""); }}
        title="新建用户"
        footer={
          <>
            <Button variant="ghost" onClick={() => { setCreating(false); setPassword(""); }}>
              取消
            </Button>
            <Button
              variant="primary"
              onClick={createUser}
              loading={busy}
              disabled={!name.trim() || password.length < 8}
            >
              创建
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <Field label="名称">
            <Input
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="例如：张三"
              maxLength={100}
            />
          </Field>
          <Field label="邮箱（可选）">
            <Input
              value={email}
              onChange={(event) => setEmail(event.target.value)}
              placeholder="zhangsan@example.com"
            />
          </Field>
          <Field label="登录密码">
            <Input type="password" value={password} minLength={8} maxLength={200} autoComplete="new-password"
              onChange={(event) => setPassword(event.target.value)} placeholder="至少 8 位" required />
          </Field>
          {formError ? (
            <p className="text-[12px] text-danger">{formError}</p>
          ) : null}
        </div>
      </Modal>

      {changingOwnPassword && <PasswordForm onClose={() => setPasswordTarget(null)} />}
      <Modal open={!!passwordTarget && !changingOwnPassword} onClose={() => { if (!busy) { setPasswordTarget(null); setPassword(""); } }}
        title={`设置 ${passwordTarget?.name ?? ""} 的密码`}
        footer={<Button variant="primary" onClick={resetPassword} loading={busy} disabled={password.length < 8}>保存密码</Button>}>
        <div className="space-y-3">
          <Field label="新密码"><Input type="password" value={password} onChange={(event) => setPassword(event.target.value)}
            minLength={8} maxLength={200} autoComplete="new-password" placeholder="至少 8 位" /></Field>
          <p className="text-[12px] text-ink-muted">保存后会退出该用户的所有已登录设备。</p>
          {formError && <ErrorBanner message={formError} />}
        </div>
      </Modal>

      <ConfirmDialog
        open={Boolean(roleTarget)}
        onClose={() => { if (!busy) setRoleTarget(null); }}
        onConfirm={() => roleTarget && patchUser(roleTarget, { role: roleTarget.role === "admin" ? "user" : "admin" })}
        title="更改角色"
        message={roleTarget && <>
          <strong className="break-all text-ink">{roleTarget.name}</strong>
          <p className="my-2 font-medium text-ink">{roleTarget.role === "admin" ? "管理员 → 普通用户" : "普通用户 → 管理员"}</p>
          {roleTarget.role === "admin" ? "更改后保留工作空间访问权限，收回管理后台权限。" : "更改后可查看全站用量，管理用户、用量限制和模型服务。"}
          {roleError && <ErrorBanner message={roleError} />}
        </>}
        confirmLabel={roleTarget?.role === "admin" ? "改为普通用户" : "设为管理员"}
        loading={busy}
      />

      <ConfirmDialog
        open={Boolean(disableTarget)}
        onClose={() => setDisableTarget(null)}
        onConfirm={() => disableTarget && disable(disableTarget)}
        title="停用用户"
        message={
          <>
            用户{" "}
            <strong className="font-semibold text-ink">
              {disableTarget?.name}
            </strong>{" "}
            的 API 访问将暂停，所有设备 token 将立即撤销。
          </>
        }
        confirmLabel="禁用"
        danger
        loading={busy}
      />

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={() => deleteTarget && remove(deleteTarget)}
        title="删除用户"
        message={
          <>
            用户{" "}
            <strong className="font-semibold text-ink">
              {deleteTarget?.name}
            </strong>{" "}
            {gateway ? " 的账号和网关上的个人数据将被永久删除。本机工作区保留在原设备上。" : " 及其助手、会话和文件等数据将被永久删除。"}
          </>
        }
        confirmLabel="永久删除"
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
  { label: "字节", bytes: 1 },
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
  const storageDefault = defaults.storage_bytes ? formatBytes(defaults.storage_bytes) : "不限";
  const close = () => { if (!pending) onClose(); };

  async function save() {
    if (pending || !changed) return;
    setPending(true);
    setError(null);
    try {
      const { changes } = await api.patch<UserUpdated>(`/v1/users/${user.id}`, token!, { quota });
      if (!changes.quota) throw new Error("请升级 API 后再保存个人配额");
      onSaved();
    } catch (e) {
      setError(errorMessage(e));
      setPending(false);
    }
  }

  return (
    <Modal open onClose={close} title={`设置 ${user.name} 的配额`} width="max-w-md" footer={<>
      <Button variant="ghost" className="mr-auto" disabled={pending || (!limit && !size)}
        onClick={() => { setLimit(""); setSize(""); setError(null); }}>恢复默认</Button>
      <Button variant="utility" onClick={close} disabled={pending}>取消</Button>
      <Button variant="primary" type="submit" form="user-quota" loading={pending} disabled={!changed}>保存配额</Button>
    </>}>
      <form id="user-quota" className="space-y-4" onSubmit={event => { event.preventDefault(); void save(); }}>
        <p className="text-[13px] text-ink-muted">保存后仅对该用户生效。留空的项目沿用系统默认值。</p>
        <div>
          <Field label={gateway ? "并发推理请求上限" : "并发对话轮次上限"}>
            <Input data-autofocus type="number" min={1} max={64} step={1} value={limit} disabled={pending}
              placeholder={`默认 ${defaults.concurrency || "不限"}`} aria-describedby="concurrency-help"
              onChange={event => setLimit(event.target.value)} />
          </Field>
          <p id="concurrency-help" className="mt-1 text-meta text-ink-muted">
            {gateway ? "填写 1 到 64 的整数。所有设备共用此上限，单台设备最多并发 4 个请求。" : "填写 1 到 64 的整数。调低上限后，已开始的对话会继续。"}
          </p>
        </div>
        <div>
          <div className="flex gap-3">
            <Field label="文件存储上限" className="min-w-0 flex-1">
              <Input type="number" min={0} max={Math.floor(1e15 / unit)} step={1} value={size} disabled={pending}
                placeholder={`默认 ${storageDefault}`} aria-describedby="storage-help"
                onChange={event => setSize(event.target.value)} />
            </Field>
            <Field label="单位" className="w-24">
              <Select value={unit} disabled={pending} onChange={event => setUnit(Number(event.target.value))}>
                {storageUnits.map(item => <option key={item.label} value={item.bytes}>{item.label}</option>)}
              </Select>
            </Field>
          </div>
          <p id="storage-help" className="mt-1 text-meta text-ink-muted">
            已用 {formatBytes(user.files_bytes)}。填 0 表示不限。达到上限后保留已有文件，暂停新增文件。
          </p>
        </div>
        {error && <ErrorBanner message={error} />}
      </form>
    </Modal>
  );
}
