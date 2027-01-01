import { localizedLabels, tr } from "@/i18n";
import { useRef, useState } from "react";
import { FolderOpen, Plus } from "lucide-react";
import { Button, ConfirmDialog, ErrorBanner, Field, Modal, Select, useToast } from "@/components/ui";
import { desktop, type FolderOptions, type FolderStatus, type LocalFolder } from "@/desktop/bridge";
import { invalidate, useAsync } from "@/hooks";

const modes = localizedLabels({ read: "只读副本", write: "可修改副本", direct: "直接读写" });
const label = (folder: LocalFolder) => folder.name + " · " + modes[folder.access];

function useFolders(bot: string) {
  return useAsync<FolderStatus>(() => desktop!.project!(bot, "status", "read"), [bot], "folders");
}

export function FolderChip({ bot, open }: { bot: string; open: () => void }) {
  const { data, error } = useFolders(bot);
  const active = data?.folders?.find((f) => f.scope === data.scope);
  if (!active && !error) return null;
  return (
    <button type="button" className="ws-folder-chip" title={active?.path ?? error ?? ""} onClick={open}>
      <FolderOpen size={15} strokeWidth={1.5} />
      <span>{active ? label(active) + (active.temporary ? tr(" · 临时") : "") : tr("查看文件夹授权")}</span>
    </button>
  );
}

type Props = { bot: string; close?: () => void };

export function DesktopProject({ bot, close }: Props) {
  const current = useFolders(bot);
  const toast = useToast();
  const [access, setAccess] = useState<LocalFolder["access"]>("read");
  const [temporary, setTemporary] = useState(!!close);
  const [adding, setAdding] = useState(false);
  const [pending, setPending] = useState<{ action: "save" | "revoke"; folder: LocalFolder }>();
  const [busy, setBusy] = useState(false);
  const lock = useRef(false);
  const [error, setError] = useState("");
  const active = current.data?.scope;
  const list = current.data?.folders ?? [];
  const showAdd = adding || !list.length;

  async function change(action: string, options: FolderOptions) {
    if (!desktop?.project || lock.current) return;
    lock.current = true;
    setBusy(true);
    setError("");
    try {
      const value = await desktop.project(bot, action, access, options);
      if (value.cancelled) return;
      current.setData(value);
      invalidate("folders");
      setAdding(false);
      if (action === "save") toast.push(value.saved ? tr("已写回 ") + value.saved + tr(" 个文件") : tr("文件已是最新"));
      else if (action === "revoke") toast.push(tr("已移除文件夹授权"));
      else {
        toast.push(value.name ? tr("正在使用「{0}」", value.name) : tr("已切回默认工作区"));
        close?.();
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      current.reload();
    } finally {
      setPending(undefined);
      setBusy(false);
      lock.current = false;
    }
  }

  const content = (
    <div className="grid min-w-0 gap-3">
      {current.error && <ErrorBanner message={current.error} onRetry={current.reload} />}
      {current.loading && !current.data && <p role="status">{tr("正在读取文件夹…")}</p>}
      {current.data && (
        <>
          <div className="flex flex-wrap items-center justify-between gap-2 text-action">
            <span>{active ? tr("默认工作区") : tr("默认工作区 · 使用中")}</span>
            {active && (
              <Button type="button" size="sm" disabled={busy} onClick={() => void change("select", { scope: "" })}>
                {tr("切回默认")}
              </Button>
            )}
          </div>
          {list.map((folder) => {
            const selected = active === folder.scope;
            return (
              <section
                key={folder.scope}
                className="grid min-w-0 gap-1 border-t border-hairline pt-3"
                aria-label={folder.name}
              >
                <strong className="text-action [overflow-wrap:anywhere]">{label(folder)}</strong>
                <span className="text-meta text-ink-muted [overflow-wrap:anywhere]">{folder.path}</span>
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-meta text-ink-muted">{folder.temporary ? tr("本次登录") : tr("长期")}</span>
                  {selected ? (
                    <span className="text-meta text-primary">{tr("使用中")}</span>
                  ) : (
                    <Button
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={() => void change("select", { scope: folder.scope })}
                    >
                      {tr("切换")}
                    </Button>
                  )}
                  {selected && folder.access === "write" && (
                    <Button
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={() => setPending({ action: "save", folder })}
                    >
                      {tr("写回项目")}
                    </Button>
                  )}
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    disabled={busy}
                    onClick={() => setPending({ action: "revoke", folder })}
                  >
                    {folder.access === "write" ? tr("移除副本") : tr("移除授权")}
                  </Button>
                </div>
              </section>
            );
          })}
          {showAdd ? (
            <fieldset disabled={busy} className="grid min-w-0 gap-3 border-t border-hairline pt-3">
              <p className="text-meta text-ink-muted">
                {tr("切换后，此助手的对话和任务共用所选目录。")}
              </p>
              <Field label={tr("授权期限")}>
                <Select
                  value={temporary ? "session" : "keep"}
                  onChange={(e) => {
                    const session = e.target.value === "session";
                    setTemporary(session);
                    if (session && access === "write") setAccess("read");
                  }}
                >
                  <option value="session">{tr("临时 · 退出账号或应用后失效")}</option>
                  <option value="keep">{tr("长期 · 保留到手动移除")}</option>
                </Select>
              </Field>
              <Field label={tr("文件夹权限")}>
                <Select value={access} onChange={(e) => setAccess(e.target.value as LocalFolder["access"])}>
                  <option value="read">{tr("只读副本")}</option>
                  {!temporary && <option value="write">{tr("可修改副本")}</option>}
                  <option value="direct">{tr("直接读写")}</option>
                </Select>
              </Field>
              <p className="text-meta text-ink-muted">
                {access === "direct"
                  ? tr("前台操作成功后自动写回新增和修改。删除仅作用于副本，原文件保留。")
                  : access === "write"
                  ? tr("在副本上修改，核对后点「写回项目」。")
                  : tr("只读取选择时的文件副本，原件保留在原处。")}
              </p>
              <p className="text-meta text-ink-muted">{tr("最多 5000 项，合计 256 MiB，单文件 64 MiB。")}</p>
              <details className="text-meta text-ink-muted">
                <summary>{tr("文件范围")}</summary>
                <p>{tr("跳过隐藏项、node_modules、target 和 __pycache__。")}</p>
              </details>
              <div className="flex flex-wrap gap-2">
                <Button
                  type="button"
                  size="sm"
                  variant="primary"
                  loading={busy}
                  onClick={() => void change("attach", { temporary })}
                >
                  {tr("选择文件夹")}
                </Button>
                {!!list.length && (
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    onClick={() => {
                      setAdding(false);
                      setError("");
                    }}
                  >
                    {tr("取消")}
                  </Button>
                )}
              </div>
            </fieldset>
          ) : (
            <Button type="button" size="sm" icon={Plus} disabled={busy} onClick={() => setAdding(true)}>
              {tr("添加文件夹")}
            </Button>
          )}
        </>
      )}
      {error && (
        <p role="alert" className="text-action text-danger">
          {error}
        </p>
      )}
      {pending && (
        <ConfirmDialog
          open
          loading={busy}
          onClose={() => {
            if (!busy) setPending(undefined);
          }}
          onConfirm={() => void change(pending.action, { scope: pending.folder.scope })}
          title={pending.action === "save" ? tr("写回「{0}」？", pending.folder.name) : tr("移除「{0}」？", pending.folder.name)}
          message={
            pending.action === "save"
              ? tr("将新增或修改的文件写回原项目，保留原项目中已从副本删除的文件。")
              : (pending.folder.scope === active ? tr("此助手运行中的任务会停止，并切回默认工作区。") : "") +
                tr("本机副本和未写回的修改会移除，原文件保留。")
          }
          confirmLabel={pending.action === "save" ? tr("写回项目") : tr("移除授权")}
          danger={pending.action === "revoke"}
        />
      )}
    </div>
  );
  return close ? (
    <Modal
      open
      title={tr("工作文件夹")}
      onClose={() => {
        if (!busy && !pending) close();
      }}
      width="max-w-md"
    >
      {content}
    </Modal>
  ) : (
    <div className="ws-detail-section">
      <span>{tr("工作文件夹")}</span>
      {content}
    </div>
  );
}
