import { useState } from "react";
import {
  RefreshCw,
  KeyRound,
  ShieldCheck,
  ShieldOff,
  Trash2,
  UserPlus,
  Users,
} from "lucide-react";
import { useAuth } from "@/auth";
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

  async function patchUser(user: AdminUser, body: Record<string, unknown>) {
    setBusy(true);
    try {
      await api.patch(`/v1/users/${user.id}`, token, body);
      users.reload();
      toast.push("用户已更新");
    } catch (error) {
      toast.push(errorMessage(error), "error");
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
      await api.patch(`/v1/users/${user.id}`, token, { disabled: true });
      setDisableTarget(null);
      users.reload();
      toast.push("用户已禁用，绑定的设备 token 已撤销");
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
    <div className="animate-fade-up">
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

      {users.error ? (
        <ErrorBanner message={users.error} onRetry={users.reload} />
      ) : (
        <Card className="overflow-hidden">
          {users.loading ? (
            <LoadingRows rows={4} columns={5} />
          ) : !rows.length ? (
            <EmptyState icon={Users} title="还没有用户" />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell mobile-cards">
                <thead>
                  <tr>
                    <th>用户</th>
                    <th>角色</th>
                    <th>状态</th>
                    <th className="hidden lg:table-cell">创建时间</th>
                    <th className="w-[220px]">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((user) => {
                    const self = user.id === me?.user?.id;
                    const disabled = Boolean(user.disabled_at);
                    const isAdmin = user.role === "admin";
                    return (
                      <tr key={user.id}>
                        <td data-label="用户">
                          <div className="flex items-center gap-2.5">
                            <span className="flex h-6 w-6 items-center justify-center rounded bg-canvas">
                              <Users size={12} className="text-ink-muted" />
                            </span>
                            <div>
                              <div className="flex items-center gap-1.5 font-semibold text-ink">
                                {user.name}
                                {self ? <Badge tone="blue">当前用户</Badge> : null}
                              </div>
                              <div className="text-[11px] text-ink-faint">
                                {user.email ?? user.id}
                              </div>
                            </div>
                          </div>
                        </td>
                        <td data-label="角色">
                          <Badge tone={isAdmin ? "purple" : "neutral"}>
                            {isAdmin ? "管理员" : "普通用户"}
                          </Badge>
                        </td>
                        <td data-label="状态">
                          {disabled ? (
                            <Badge tone="red">已禁用</Badge>
                          ) : (
                            <Badge tone="green">活跃</Badge>
                          )}
                          {!user.has_password && <Badge tone="orange">未设置登录密码</Badge>}
                        </td>
                        <td data-label="创建时间" className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                          {formatDate(user.created_at)}
                        </td>
                        <td>
                          <div className="flex flex-wrap items-center gap-1">
                            <button type="button" disabled={busy || self}
                              onClick={() => { setPasswordTarget(user); setPassword(""); setFormError(null); }}
                              className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px]">
                              <KeyRound size={13} />设置密码
                            </button>
                            <button
                              type="button"
                              disabled={busy || self}
                              onClick={() =>
                                patchUser(user, {
                                  role: isAdmin ? "user" : "admin",
                                })
                              }
                              className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px] disabled:opacity-40"
                              title={isAdmin ? "降为普通用户" : "提升为管理员"}
                            >
                              <ShieldCheck size={13} />
                              {isAdmin ? "降级" : "升为管理员"}
                            </button>
                            <button
                              type="button"
                              disabled={busy || self}
                              onClick={() => {
                                if (disabled) {
                                  void patchUser(user, { disabled: false });
                                } else {
                                  setDisableTarget(user);
                                }
                              }}
                              className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px] disabled:opacity-40"
                              title={disabled ? "启用用户" : "禁用用户"}
                            >
                              <ShieldOff size={13} />
                              {disabled ? "启用" : "禁用"}
                            </button>
                            <button
                              type="button"
                              disabled={busy || self}
                              onClick={() => setDeleteTarget(user)}
                              className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px] text-[#b42318] disabled:opacity-40"
                              title="删除用户"
                            >
                              <Trash2 size={13} />
                              删除
                            </button>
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
            <p className="text-[12px] text-[#b42318]">{formError}</p>
          ) : null}
          <p className="text-[12px] text-ink-faint">
            用户创建后即可用名称和密码登录 Web 控制台，拥有独立的 Bot、会话和凭证。
          </p>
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
        open={Boolean(disableTarget)}
        onClose={() => setDisableTarget(null)}
        onConfirm={() => disableTarget && disable(disableTarget)}
        title="禁用用户？"
        message={
          <>
            用户{" "}
            <strong className="font-semibold text-ink">
              {disableTarget?.name}
            </strong>{" "}
            将无法访问 API，其所有设备 token 会立即失效。之后可以重新启用。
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
        title="删除用户？"
        message={
          <>
            用户{" "}
            <strong className="font-semibold text-ink">
              {deleteTarget?.name}
            </strong>{" "}
            及其 Bot、会话、文件等数据会被永久删除，无法恢复。建议先创建一份备份。
          </>
        }
        confirmLabel="永久删除"
        danger
        loading={busy}
      />
    </div>
  );
}
