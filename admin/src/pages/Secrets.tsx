import { useState } from "react";
import { Link } from "react-router-dom";
import {
  Globe,
  KeyRound,
  Lock,
  Plus,
  RefreshCw,
  RotateCw,
  Trash2,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  CardHeader,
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
import type {
  BrowserCredential,
  BrowserCredentialsResponse,
  SecretEntry,
  SecretsResponse,
} from "@/types";

export function SecretsPage({ title = "密钥与凭据", embedded = false }: { title?: string; embedded?: boolean }) {
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle(embedded ? "服务与凭证" : title);

  const secrets = useAsync(
    () => api.get<SecretsResponse>("/v1/secrets", token),
    [token],
  );
  const credentials = useAsync(
    () => api.get<BrowserCredentialsResponse>("/v1/browser/credentials", token),
    [token],
  );

  const [editing, setEditing] = useState<SecretEntry | "new" | null>(null);
  const [secretName, setSecretName] = useState("");
  const [secretValue, setSecretValue] = useState("");
  const [deleteSecret, setDeleteSecret] = useState<SecretEntry | null>(null);
  const [credentialForm, setCredentialForm] =
    useState<BrowserCredential | "new" | null>(null);
  const [site, setSite] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [deleteCredential, setDeleteCredential] =
    useState<BrowserCredential | null>(null);
  const [busy, setBusy] = useState(false);

  const vaultDisabled = secrets.error?.includes("SECRETS_KEY") ?? false;

  function openSecret(entry: SecretEntry | "new") {
    setEditing(entry);
    setSecretName(entry === "new" ? "" : entry.name);
    setSecretValue("");
  }

  function closeSecret() { setEditing(null); setSecretValue(""); }
  function closeCredential() { setCredentialForm(null); setPassword(""); }

  async function saveSecret() {
    if (editing === null) return;
    setBusy(true);
    try {
      await api.put(
        `/v1/secrets/${encodeURIComponent(secretName.trim())}`,
        token,
        { value: secretValue },
      );
      closeSecret();
      secrets.reload();
      toast.push("密钥已保存");
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function removeSecret(entry: SecretEntry) {
    setBusy(true);
    try {
      await api.delete(`/v1/secrets/${encodeURIComponent(entry.name)}`, token);
      setDeleteSecret(null);
      secrets.reload();
      toast.push("密钥已删除");
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function rotate() {
    setBusy(true);
    try {
      const result = await api.post<{ rotated: number }>(
        "/v1/secrets/rotate",
        token,
      );
      secrets.reload();
      toast.push(`已用当前主密钥重新加密 ${result.rotated} 条密钥`);
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  function openCredential(entry: BrowserCredential | "new") {
    setCredentialForm(entry);
    setSite(entry === "new" ? "" : `${entry.scheme ?? "https"}://${entry.site}${entry.port ? `:${entry.port}` : ""}`);
    setUsername(entry === "new" ? "" : entry.username);
    setPassword("");
  }

  async function saveCredential() {
    if (credentialForm === null) return;
    setBusy(true);
    try {
      await api.put("/v1/browser/credentials", token, {
        site: site.trim(),
        username: username.trim(),
        password,
        username_selector:
          credentialForm === "new" ? undefined : credentialForm.username_selector,
        password_selector:
          credentialForm === "new" ? undefined : credentialForm.password_selector,
      });
      closeCredential();
      credentials.reload();
      toast.push("凭据已保存");
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  async function removeCredential(entry: BrowserCredential) {
    setBusy(true);
    try {
      await api.delete("/v1/browser/credentials", token, { site: entry.site });
      setDeleteCredential(null);
      credentials.reload();
      toast.push("凭据已删除");
    } catch (error) {
      toast.push(errorMessage(error), "error");
    } finally {
      setBusy(false);
    }
  }

  const secretRows = (secrets.data?.entries ?? []).filter((entry) => !entry.name.startsWith("browser_credential."));
  const credentialRows = credentials.data?.credentials ?? [];

  return (
    <div className="animate-fade-up">
      <PageHeader
        level={embedded ? 2 : 1}
        title={title}
        actions={
          <>
            <Button
              variant="utility"
              icon={RefreshCw}
              onClick={() => {
                secrets.reload();
                credentials.reload();
              }}
              loading={secrets.loading || credentials.loading}
            >
              刷新
            </Button>
            <Button
              variant="utility"
              icon={RotateCw}
              onClick={rotate}
              loading={busy}
              disabled={vaultDisabled}
            >
              重新加密
            </Button>
            <Button
              variant="primary"
              icon={Plus}
              onClick={() => openSecret("new")}
              disabled={vaultDisabled}
            >
              新增密钥
            </Button>
          </>
        }
      />

      <p className="mb-3 text-[12px] leading-relaxed text-ink-muted">
        凭证保存在你的账号中，助手通过名称调用。
        <Link to="/connections" className="app-link ml-1">连接外部 MCP 服务</Link>
      </p>

      <div className="space-y-3">
        <Card className="overflow-hidden">
          <CardHeader
            title="加密密钥库"
            action={
              vaultDisabled ? (
                <Badge tone="orange">未启用</Badge>
              ) : (
                <Badge tone="green">已启用</Badge>
              )
            }
          />
          {vaultDisabled ? (
            <EmptyState
              icon={Lock}
              title="启用密钥库"
              description="管理员可在服务端配置密钥。服务启动时会自动生成加密主密钥。"
            />
          ) : secrets.loading ? (
            <LoadingRows rows={3} columns={3} />
          ) : secrets.error ? (
            <ErrorBanner message={secrets.error} onRetry={secrets.reload} />
          ) : !secretRows.length ? (
            <EmptyState
              icon={KeyRound}
              title="添加第一个密钥"
              description="保存外部服务所需的访问密钥或授权凭证，供已连接的服务在授权范围内使用。"
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell mobile-cards">
                <thead>
                  <tr>
                    <th>名称</th>
                    <th className="hidden md:table-cell">密钥版本</th>
                    <th className="hidden lg:table-cell">更新时间</th>
                    <th className="w-[150px]">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {secretRows.map((entry) => (
                    <tr key={entry.name}>
                      <td className="font-mono text-[12px] font-semibold text-ink">
                        {entry.name}
                      </td>
                      <td data-label="密钥版本" className="hidden md:table-cell">
                        <Badge tone="neutral">{entry.key_id}</Badge>
                      </td>
                      <td data-label="更新时间" className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatDate(entry.updated_at)}
                      </td>
                      <td>
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => openSecret(entry)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                          >
                            <KeyRound size={16} strokeWidth={1.5} />
                            更新
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteSecret(entry)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px] text-danger"
                          >
                            <Trash2 size={16} strokeWidth={1.5} />
                            删除
                          </button>
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Card>

        <Card className="overflow-hidden">
          <CardHeader
            title="浏览器登录凭据"
            action={
              <Button
                variant="utility"
                size="sm"
                icon={Plus}
                onClick={() => openCredential("new")}
                disabled={vaultDisabled}
              >
                新增
              </Button>
            }
          />
          {credentials.loading ? (
            <LoadingRows rows={2} columns={3} />
          ) : credentials.error ? (
            <ErrorBanner
              message={credentials.error}
              onRetry={credentials.reload}
            />
          ) : !credentialRows.length ? (
            <EmptyState
              icon={Globe}
              title="添加站点凭据"
              description="保存站点账号密码，浏览器工具在自动登录时会按站点取用。"
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell mobile-cards">
                <thead>
                  <tr>
                    <th>站点</th>
                    <th>账号</th>
                    <th className="hidden lg:table-cell">更新时间</th>
                    <th className="w-[150px]">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {credentialRows.map((entry) => (
                    <tr key={`${entry.site}-${entry.username}`}>
                      <td>
                        <div className="font-semibold text-ink">{entry.site}</div>
                        <div className="text-[12px] text-ink-faint">
                          {entry.scheme}:// · 端口 {entry.port}
                        </div>
                      </td>
                      <td data-label="账号" className="font-mono text-[12px] text-ink-muted">
                        {entry.username}
                      </td>
                      <td data-label="更新时间" className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatDate(entry.updated_at)}
                      </td>
                      <td>
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => openCredential(entry)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                          >
                            <KeyRound size={16} strokeWidth={1.5} />
                            更新
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteCredential(entry)}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px] text-danger"
                          >
                            <Trash2 size={16} strokeWidth={1.5} />
                            删除
                          </button>
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      </div>

      <Modal
        open={editing !== null}
        onClose={closeSecret}
        title={editing === "new" ? "新增密钥" : "更新密钥"}
        footer={
          <>
            <Button variant="ghost" onClick={closeSecret}>
              取消
            </Button>
            <Button
              variant="primary"
              onClick={saveSecret}
              loading={busy}
              disabled={!secretName.trim() || !secretValue}
            >
              保存
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <Field label="名称">
            <Input
              value={secretName}
              onChange={(event) => setSecretName(event.target.value)}
              placeholder="例如：OPENAI_API_KEY"
              disabled={editing !== "new"}
              maxLength={64}
            />
          </Field>
          <Field label="值">
            <Input
              type="password"
              value={secretValue}
              onChange={(event) => setSecretValue(event.target.value)}
              placeholder="粘贴密钥内容"
              autoComplete="new-password"
            />
          </Field>
          <p className="text-[12px] text-ink-faint">
            名称支持字母、数字与 <code className="font-mono">_ - .</code>；
            密钥加密保存，可按名称更新或删除。
          </p>
        </div>
      </Modal>

      <Modal
        open={credentialForm !== null}
        onClose={closeCredential}
        title={
          credentialForm === "new" ? "新增站点凭据" : "更新站点凭据"
        }
        footer={
          <>
            <Button variant="ghost" onClick={closeCredential}>
              取消
            </Button>
            <Button
              variant="primary"
              onClick={saveCredential}
              loading={busy}
              disabled={!site.trim() || !username.trim() || !password}
            >
              保存
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <Field label="站点">
            <Input
              value={site}
              onChange={(event) => setSite(event.target.value)}
              placeholder="例如：github.com"
            />
          </Field>
          <Field label="账号">
            <Input
              value={username}
              onChange={(event) => setUsername(event.target.value)}
              placeholder="登录名或邮箱"
            />
          </Field>
          <Field label="密码">
            <Input
              type="password"
              value={password}
              onChange={(event) => setPassword(event.target.value)}
              placeholder="登录密码"
              autoComplete="new-password"
            />
          </Field>
        </div>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleteSecret)}
        onClose={() => setDeleteSecret(null)}
        onConfirm={() => deleteSecret && removeSecret(deleteSecret)}
        title="删除密钥？"
        message={
          <>
            密钥{" "}
            <strong className="font-mono font-semibold text-ink">
              {deleteSecret?.name}
            </strong>{" "}
            将被删除。关联服务需要新的密钥完成认证。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />

      <ConfirmDialog
        open={Boolean(deleteCredential)}
        onClose={() => setDeleteCredential(null)}
        onConfirm={() => deleteCredential && removeCredential(deleteCredential)}
        title="删除站点凭据？"
        message={
          <>
            将删除 {deleteCredential?.site} 上账号{" "}
            <strong className="font-mono font-semibold text-ink">
              {deleteCredential?.username}
            </strong>{" "}
            的自动登录凭据。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}
