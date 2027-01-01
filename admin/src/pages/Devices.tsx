import { tr } from "@/i18n";
import { useState } from "react";
import {
  Check,
  Copy,
  KeyRound,
  Laptop,
  Plus,
  ShieldOff,
  RefreshCw,
} from "lucide-react";
import { useAuth } from "@/auth";
import { useDevMode } from "@/devMode";
import { api, errorMessage, formatDate, formatRelative } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  LoadingRows,
  Modal,
  PageHeader,
  useToast,
} from "@/components/ui";
import type { Device } from "@/types";

export function DevicesPage() {
  const { token: authToken, me, loginWithToken, logout } = useAuth();
  const { devMode } = useDevMode();
  const token = authToken!;
  const toast = useToast();
  const [rotateTarget, setRotateTarget] = useState<Device | null>(null);
  const [revokeTarget, setRevokeTarget] = useState<Device | null>(null);
  const [busy, setBusy] = useState(false);
  const [newToken, setNewToken] = useState<string | null>(null);
  const [pairCode, setPairCode] = useState<string | null>(null);
  const [codeCopied, setCodeCopied] = useState(false);
  const [copied, setCopied] = useState(false);
  useDocumentTitle(tr("登录设备"));

  const devices = useAsync(
    () => api.get<Device[]>("/v1/devices", token),
    [token],
  );

  async function rotate() {
    if (!rotateTarget) return;
    setBusy(true);
    try {
      const result = await api.post<{ device_id: string; token: string }>(
        `/v1/devices/${rotateTarget.id}/rotate`,
        token,
      );
      setNewToken(result.token);
      setRotateTarget(null);
      const wasCurrent = rotateTarget.id === me?.device_id;
      if (wasCurrent) {
        await loginWithToken(result.token);
      } else {
        devices.reload();
      }
      toast.push(tr("设备 token 已轮换"));
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  async function revoke() {
    if (!revokeTarget) return;
    setBusy(true);
    try {
      await api.delete(`/v1/devices/${revokeTarget.id}`, token);
      toast.push(tr("设备已撤销"));
      const wasCurrent = revokeTarget.id === me?.device_id;
      setRevokeTarget(null);
      if (wasCurrent) {
        logout();
      } else {
        devices.reload();
      }
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  async function createCode() {
    setBusy(true);
    try {
      const result = await api.post<{ code: string; expires_in: number }>(
        "/v1/pair/codes",
        token,
      );
      setPairCode(result.code);
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  async function copyCode() {
    if (!pairCode) return;
    try {
      await navigator.clipboard.writeText(pairCode);
      setCodeCopied(true);
      window.setTimeout(() => setCodeCopied(false), 1600);
    } catch {
      toast.push(tr("可选中文本手动复制"), "error");
    }
  }

  async function copyToken() {
    if (!newToken) return;
    try {
      await navigator.clipboard.writeText(newToken);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      toast.push(tr("可选中文本手动复制"), "error");
    }
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title={tr("登录设备")}
        actions={
          <>
            <Button
              variant="utility"
              icon={RefreshCw}
              onClick={devices.reload}
              loading={devices.loading}
            >
              {tr("刷新")}
            </Button>
            <Button variant="primary" icon={Plus} onClick={createCode} loading={busy}>
              {tr("添加设备")}
            </Button>
          </>
        }
      />

      {devices.error ? (
        <ErrorBanner message={devices.error} onRetry={devices.reload} />
      ) : (
        <Card className="overflow-hidden">
          {devices.loading ? (
            <LoadingRows rows={4} columns={4} />
          ) : !devices.data?.length ? (
            <EmptyState icon={KeyRound} title={tr("连接第一台设备")} />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell mobile-cards mobile-summary [&_th]:px-3 [&_td]:px-3">
                <thead>
                  <tr>
                    <th>{tr("设备")}</th>
                    <th className="hidden md:table-cell">{tr("平台")}</th>
                    <th className="hidden lg:table-cell">{tr("最近活跃")}</th>
                    <th>{tr("状态")}</th>
                    <th className="hidden lg:table-cell">{tr("创建时间")}</th>
                    <th className="w-px text-center">{tr("操作")}</th>
                  </tr>
                </thead>
                <tbody>
                  {devices.data.map((device) => {
                    const current = device.id === me?.device_id;
                    return (
                      <tr key={device.id}>
                        <td data-label={tr("设备")}>
                          <div className="flex items-center gap-2">
                            <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-canvas">
                              <Laptop size={16} strokeWidth={1.5} className="text-ink-muted" />
                            </span>
                            <div className="min-w-0">
                              <div className="flex flex-wrap items-center gap-x-2 font-semibold text-ink" title={device.id}>
                                <span>{device.name}</span>
                                {current ? (
                                  <span className="shrink-0 text-[12px] font-normal text-ink-muted">{tr("当前设备")}</span>
                                ) : null}
                              </div>
                              <span className="text-[12px] font-normal text-ink-muted md:hidden">{device.platform}{device.last_seen_at && " · "+formatRelative(device.last_seen_at)}</span>
                              {devMode && <details className="text-[12px] font-normal text-ink-muted"><summary>{tr("设备 ID")}</summary><code className="break-all">{device.id}</code></details>}
                            </div>
                          </div>
                        </td>
                        <td data-label={tr("平台")} className="hidden md:table-cell">
                          <span className="block w-max max-w-24">{device.platform}</span>
                        </td>
                        <td data-label={tr("最近活跃")} className="hidden whitespace-nowrap text-[12px] text-ink-muted lg:table-cell">
                          {device.last_seen_at
                            ? formatRelative(device.last_seen_at)
                            : tr("从未")}
                        </td>
                        <td data-label={tr("状态")} className="whitespace-nowrap">
                          {device.revoked_at ? (
                            <Badge tone="red">{tr("已撤销")}</Badge>
                          ) : device.has_push ? (
                            <Badge tone="green">{tr("已开启推送")}</Badge>
                          ) : (
                            <span className="text-[13px] text-ink-muted">{tr("活跃")}</span>
                          )}
                        </td>
                        <td data-label={tr("创建时间")} className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                          {formatDate(device.created_at)}
                        </td>
                        <td data-label={tr("操作")}>
                          <div className="-mx-2 flex items-center gap-1">
                            {devMode && (
                              <button
                                type="button"
                                onClick={() => setRotateTarget(device)}
                                disabled={Boolean(device.revoked_at)}
                                className="btn btn-ghost h-8 gap-2 px-2 text-[13px] disabled:opacity-40"
                                title={tr("轮换 token")}
                              >
                                <KeyRound size={16} strokeWidth={1.5} />
                                {tr("轮换")}
                              </button>
                            )}
                            <button
                              type="button"
                              onClick={() => setRevokeTarget(device)}
                              disabled={Boolean(device.revoked_at)}
                              className="btn btn-ghost h-8 gap-2 px-2 text-[13px] text-danger disabled:opacity-40"
                              title={tr("移除该设备登录")}
                            >
                              <ShieldOff size={16} strokeWidth={1.5} />
                              {tr("撤销")}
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

      <ConfirmDialog
        open={Boolean(rotateTarget)}
        onClose={() => setRotateTarget(null)}
        onConfirm={rotate}
        title={tr("轮换设备 token？")}
        message={
          <>
            {tr("设备")}{" "}
            <strong className="font-semibold text-ink">{rotateTarget?.name}</strong>{" "}
            {tr("将立即启用新 token 并撤销旧 token。新 token 会在本次操作中显示一次。")}
          </>
        }
        confirmLabel={tr("轮换")}
        loading={busy}
      />

      <ConfirmDialog
        open={Boolean(revokeTarget)}
        onClose={() => setRevokeTarget(null)}
        onConfirm={revoke}
        title={tr("撤销设备？")}
        message={
          <>
            {revokeTarget?.id === me?.device_id
              ? tr("这是当前设备；撤销后你会立即退出控制台。")
              : tr("设备 {0} 的 API 访问权限将被撤销。", revokeTarget?.name ?? "")}
          </>
        }
        confirmLabel={tr("撤销")}
        danger
        loading={busy}
      />

      <Modal
        open={Boolean(pairCode)}
        onClose={() => {
          setPairCode(null);
          setCodeCopied(false);
        }}
        title={tr("配对码")}
        width="max-w-sm"
        footer={
          <Button
            variant="primary"
            onClick={() => {
              setPairCode(null);
              setCodeCopied(false);
            }}
          >
            {tr("完成")}
          </Button>
        }
      >
        <div className="rounded-lg border border-hairline bg-canvas p-4 text-center">
          <code className="text-[26px] font-semibold tracking-[0.3em] text-ink">
            {pairCode}
          </code>
          <div className="mt-1 text-[12px] text-ink-faint">{tr("10 分钟内有效，仅可使用一次")}</div>
        </div>
        <Button
          variant="utility"
          icon={codeCopied ? Check : Copy}
          onClick={copyCode}
          className="mt-3"
        >
          {codeCopied ? tr("已复制") : tr("复制配对码")}
        </Button>
      </Modal>

      <Modal
        open={Boolean(newToken)}
        onClose={() => {
          setNewToken(null);
          setCopied(false);
        }}
        title={tr("新的设备 token")}
        width="max-w-lg"
        footer={
          <Button
            variant="primary"
            onClick={() => {
              setNewToken(null);
              setCopied(false);
            }}
          >
            {tr("我已保存")}
          </Button>
        }
      >
        <div className="rounded-lg border border-hairline bg-canvas p-3">
          <code className="block break-all text-[12px] leading-relaxed text-ink-secondary">
            {newToken}
          </code>
        </div>
        <Button
          variant="utility"
          icon={copied ? Check : Copy}
          onClick={copyToken}
          className="mt-3"
        >
          {copied ? tr("已复制") : tr("复制 token")}
        </Button>
      </Modal>
    </div>
  );
}
