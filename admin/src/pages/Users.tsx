import { animateList } from "@/components/listMotion";
import { useEffect, useRef, useState } from "react";
import type { UserResources } from "@/api-types/UserResources";
import type { UserUpdated } from "@/api-types/UserUpdated";
import {
  Check,
  Copy,
  Gauge,
  RefreshCw,
  KeyRound,
  ShieldCheck,
  ShieldOff,
  Trash2,
  UserPlus,
  Users,
} from "lucide-react";
import { useAuth } from "@/auth";
import { UserAvatar } from "@/workspace/BotAvatar";
import { api, errorMessage, formatDate } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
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
  PageHeader,
  useToast,
} from "@/components/ui";
import type { AdminUser, UsersResponse } from "@/types";

export function UsersPage() {
  const [resourceUser,selectUser]=useState<AdminUser>();
  const { token: authToken, me } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle("用户");

  const users = useAsync(
    () => api.get<UsersResponse>("/v1/users", token),
    [token],
  );

  const [creating, setCreating] = useState(false);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [passwordTarget, setPasswordTarget] = useState<AdminUser | null>(null);
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [roleError, setRoleError] = useState<string | null>(null);
  const [roleTarget, setRoleTarget] = useState<AdminUser | null>(null);
  const [disableTarget, setDisableTarget] = useState<AdminUser | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<AdminUser | null>(null);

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

  async function patchUser(user: AdminUser, body: { role: string } | { disabled: false }) {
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
    if (!passwordTarget) return;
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

  async function disable(user: AdminUser) {
    setBusy(true);
    try {
      const {changes}=await api.patch<UserUpdated>(`/v1/users/${user.id}`, token, { disabled: true });
      setDisableTarget(null);
      users.reload();
      selectUser(undefined);
      toast.push(`账号已停用，已撤销 ${changes.revoked_devices??0} 台设备，取消 ${changes.cancelled_turns??0} 个任务。${changes.execution_pending?"执行器恢复连接后将继续清理。":`已停止 ${changes.stopped_processes??0} 组进程。`}`);
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function remove(user: AdminUser) {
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

  return (
    <div className="animate-fade-up max-w-[1140px]">
      <PageHeader
        title="用户"
        actions={
          <>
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
          </>
        }
      />

      {resourceUser && <ResourceUsage key={resourceUser.id} user={resourceUser} close={()=>selectUser(undefined)}/>}
      {users.error ? (
        <ErrorBanner message={users.error} onRetry={users.reload} />
      ) : (
        <Card className="overflow-hidden">
          {users.loading ? (
            <LoadingRows rows={4} columns={5} />
          ) : !rows.length ? (
            <EmptyState icon={Users} title="创建第一位用户" />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th>用户</th>
                    <th>角色</th>
                    <th>状态</th>
                    <th>创建时间</th>
                    <th className="text-right">操作</th>
                  </tr>
                </thead>
                <tbody ref={animateList}>
                  {rows.map((user) => {
                    const self = user.id === me?.user?.id;
                    const disabled = Boolean(user.disabled_at);
                    const isAdmin = user.role === "admin";
                    return (
                      <tr
                        key={user.id}
                        className={resourceUser?.id === user.id ? "bg-primary-wash/40" : undefined}
                      >
                        <td data-label="用户">
                          <div className="flex items-center gap-3">
                            <UserAvatar user={user} size="md" />
                            <div className="min-w-0">
                              <div className="flex items-center gap-2 font-medium text-ink">
                                <span className="truncate">{user.name}</span>
                                {self ? <span className="text-[12px] font-normal text-ink-muted">当前用户</span> : null}
                              </div>
                              {user.email ? (
                                <div className="truncate font-mono text-[12px] text-ink-faint">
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
                              <Badge tone="orange">待设置登录密码</Badge>
                            ) : (
                              <Badge tone="green" dot="var(--color-positive)">活跃</Badge>
                            )}
                          </div>
                        </td>
                        <td className="whitespace-nowrap text-[12px] text-ink-faint tabular-nums">
                          {formatDate(user.created_at)}
                        </td>
                        <td>
                          <div className="flex flex-wrap items-center justify-end gap-1 sm:flex-nowrap">
                            <button
                              type="button"
                              className="btn btn-ghost btn-sm gap-2 px-2 text-[13px]"
                              aria-label={`查看 ${user.name} 的资源`}
                              onClick={() => selectUser(user)}
                            >
                              <Gauge size={16} strokeWidth={1.5} />
                              资源
                            </button>
                            {!self && <>
                              <button
                                type="button"
                                disabled={busy}
                                onClick={() => { setPasswordTarget(user); setPassword(""); setFormError(null); }}
                                className="btn btn-ghost btn-sm gap-2 px-2 text-[13px]"
                              >
                                <KeyRound size={16} strokeWidth={1.5} />
                                设置密码
                              </button>
                              <button
                                type="button"
                                disabled={busy}
                                onClick={() => { setRoleError(null); setRoleTarget(user); }}
                                className="btn btn-ghost btn-sm gap-2 px-2 text-[13px] disabled:opacity-40"
                                aria-label={`更改 ${user.name} 的角色`}
                              >
                                <ShieldCheck size={16} strokeWidth={1.5} />
                                更改角色
                              </button>
                              <button
                                type="button"
                                disabled={busy}
                                onClick={() => {
                                  if (disabled) {
                                    void patchUser(user, { disabled: false });
                                  } else {
                                    setDisableTarget(user);
                                  }
                                }}
                                className="btn btn-ghost btn-sm gap-2 px-2 text-[13px] disabled:opacity-40"
                                title={disabled ? "启用用户" : "禁用用户"}
                              >
                                <ShieldOff size={16} strokeWidth={1.5} />
                                {disabled ? "启用" : "禁用"}
                              </button>
                              <button
                                type="button"
                                disabled={busy}
                                onClick={() => setDeleteTarget(user)}
                                className="btn btn-ghost btn-sm gap-2 px-2 text-[13px] text-danger hover:bg-danger-wash hover:text-danger disabled:opacity-40"
                                title="删除用户"
                              >
                                <Trash2 size={16} strokeWidth={1.5} />
                                删除
                              </button>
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

      <Modal open={Boolean(passwordTarget)} onClose={() => { setPasswordTarget(null); setPassword(""); }}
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
          {roleTarget.role === "admin" ? "更改后保留工作空间访问权限，收回管理后台权限。" : "更改后可管理其他用户、模型和实例配置。"}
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
            及其助手、会话和文件等数据将被永久删除。
          </>
        }
        confirmLabel="永久删除"
        danger
        loading={busy}
      />
    </div>
  );
}

function QuotaMeter({ label, used, cap, text }: { label: string; used: number; cap: number; text: string }) {
  const ratio = cap > 0 ? Math.min(100, Math.round((used / cap) * 100)) : 0;
  const tone = ratio >= 100 ? "danger" : ratio >= 80 ? "warning" : "normal";
  return (
    <div className="space-y-2">
      <div className="flex items-baseline justify-between gap-2 text-[12px]">
        <span className="text-ink-muted">{label}</span>
        <span className="font-mono text-ink tabular-nums">{text}</span>
      </div>
      {cap > 0 ? (
        <div className="ui-quota-track" role="progressbar" aria-label={label} aria-valuenow={ratio} aria-valuemin={0} aria-valuemax={100}>
          <div className="ui-quota-fill" data-tone={tone} style={{ width: `${ratio}%` }} />
        </div>
      ) : null}
    </div>
  );
}

function ResourceUsage({user,close}:{user:AdminUser;close:()=>void}){
  const {token}=useAuth();
  const [copiedId, setCopiedId] = useState(false);
  const section=useRef<HTMLElement>(null);
  useEffect(()=>{section.current?.scrollIntoView({block:"start"});},[]);
  const status=useAsync(signal=>api.get<UserResources>(`/v1/users/${user.id}/resources`,token!,undefined,signal),[token,user.id]);
  const data=status.data,x=data?.execution;
  const bytes=(n:number)=>n<1024?`${n} B`:n<1024*1024?`${(n/1024).toFixed(1)} KB`:`${(n/1048576).toFixed(1)} MB`;
  const space=(n:number,cap:number)=>bytes(n)+(cap?" / "+bytes(cap):"");
  const amount=(n:number)=>"$"+(n/1e6).toLocaleString("en-US",{minimumFractionDigits:2,maximumFractionDigits:6});
  const localReset = (() => {
    const utc = new Date();
    utc.setUTCHours(0, 0, 0, 0);
    return utc.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  })();
  async function copyUserId() {
    try {
      await navigator.clipboard.writeText(user.id);
      setCopiedId(true);
      window.setTimeout(() => setCopiedId(false), 1600);
    } catch {
      void 0;
    }
  }
  return <section ref={section} aria-label="账号资源" className="scroll-mt-20 mb-4 rounded-xl border border-hairline bg-surface p-5 text-sm">
    <div className="mb-4 flex flex-wrap items-center gap-2">
      <div className="mr-auto flex items-center gap-2">
        <h2 className="font-semibold text-ink">{user.name} · 账号资源</h2>
        <button
          type="button"
          onClick={() => void copyUserId()}
          title={user.id}
          aria-label="复制用户 ID"
          className="inline-flex items-center gap-1 rounded-md border border-hairline bg-canvas px-2 py-0.5 font-mono text-[11px] text-ink-muted hover:text-ink"
        >
          <span>{user.id.slice(0, 8)}</span>
          {copiedId ? <Check size={16} strokeWidth={1.75} /> : <Copy size={16} strokeWidth={1.5} />}
        </button>
      </div>
      <Button variant="secondary" size="sm" onClick={status.reload} loading={status.loading}>刷新用量</Button>
      <Button variant="ghost" size="sm" onClick={close}>收起</Button>
    </div>
    {status.error&&<ErrorBanner message={status.error} onRetry={status.reload}/>}
    {data&&<div className="space-y-4">
      <div className="grid gap-4 md:grid-cols-3">
        {x && <QuotaMeter label="工作区及附件" used={x.bytes} cap={x.limits.storage_bytes} text={space(x.bytes, x.limits.storage_bytes)} />}
        <QuotaMeter label="账号文件" used={data.files_bytes} cap={data.files_limit} text={space(data.files_bytes, data.files_limit)} />
        {data.daily_micros > 0 && (
          <QuotaMeter
            label="今日模型用量及预留"
            used={data.reserved_and_spent_micros}
            cap={data.daily_micros}
            text={`${amount(data.reserved_and_spent_micros)} / ${amount(data.daily_micros)}`}
          />
        )}
      </div>
      <div className="grid gap-3 border-t border-hairline pt-3 text-[12px] text-ink-muted tabular-nums md:grid-cols-3">
        {data.execution_pending&&<div className="md:col-span-3">执行器恢复连接后将同步账号状态</div>}
        {x?<><div>执行环境 · {x.sandbox==="none"?"主机":x.sandbox} · {x.network||x.sandbox==="none"?"主机网络":"隔离网络"} · {x.suspended?"已暂停":"已连接"}</div>
          <div>运行中 · {x.active} / {x.limits.simultaneous} 组进程</div>
          <div>每次执行上限 · {x.limits.wall_seconds} 秒{x.limits.cpu_seconds>0&&` · CPU ${x.limits.cpu_seconds} 秒`}{x.limits.memory_bytes>0&&` · 内存 ${bytes(x.limits.memory_bytes)}`}</div></>:<div className="md:col-span-3">等待执行器连接</div>}
        {data.daily_micros>0&&<div className="md:col-span-3">每千 Token 预估单价：输入 {amount(data.input_per_ktok)}，输出 {amount(data.output_per_ktok)} · 每日 {localReset}（本地时间）更新额度</div>}
      </div>
    </div>}
  </section>;
}
