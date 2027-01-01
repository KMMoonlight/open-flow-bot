import { useEffect, useRef, useSyncExternalStore } from "react";
import { Link, useLocation } from "react-router-dom";
import { ArrowUpCircle, CheckCircle2, Download, ExternalLink, FolderOpen, RefreshCw, RotateCw, X } from "lucide-react";
import { formatBytes } from "@/api";
import { Button, IconButton } from "@/components/ui";
import { tr } from "@/i18n";
import type { DesktopUpdates } from "./updates";

function issueMessage(issue: string) {
  switch (issue) {
    case "unpublished": return tr("GitHub 暂无可访问的公开正式版");
    case "network": return tr("连接 GitHub 失败，请检查网络后重试");
    case "limited": return tr("GitHub 暂时限制了请求，请稍后再检查");
    case "invalid": return tr("发布信息或安装包校验值有误，请稍后再检查");
    case "incompatible": return tr("新版暂缺适配这台 Mac 的安装包");
    case "expired": return tr("版本信息已变化，请重新检查更新");
    case "integrity": return tr("安装包校验失败，请重新下载");
    case "save": return tr("安装包保存失败，请重新选择保存位置");
    case "reveal": return tr("请在保存位置查找安装包，或重新下载");
    case "busy": return tr("正在处理更新，请稍后重试");
    case "missing": return tr("读取安装包失败，请重新下载");
    case "identity": return tr("应用标识、版本或签名校验失败，请检查更新说明并重新下载");
    case "location": return tr("当前位置需要手动安装。请退出 OpenFlow，打开 DMG，将新版拖入「应用程序」。");
    case "install": return tr("准备安装失败，请检查可用空间后重试，或在访达中打开 DMG 手动安装。");
    case "restart": return tr("新版启动失败，已恢复旧版。请重试或在访达中打开 DMG 手动安装。");
    case "restore": return tr("新版启动失败，恢复旧版也失败了。请在访达中打开 DMG 手动安装。");
    case "cancel": return tr("取消下载失败，请重试");
    default: return tr("下载失败，请检查网络后重试");
  }
}

export function UpdateNotice({ updates, leave }: { updates: DesktopUpdates; leave?: () => void }) {
  const { phase, percent, release, dismissed, saved } = useSyncExternalStore(updates.subscribe, updates.read);
  useEffect(() => updates.watch(), [updates]);
  if (!release || dismissed === release.version) return null;
  const active = phase === "downloading" || phase === "cancelling";
  const Icon = active ? Download : saved ? CheckCircle2 : ArrowUpCircle;
  return (
    <div className="mb-1 flex items-center gap-1">
      <Link className="ws-hub-link min-w-0 flex-1" to="/settings#desktop-update" onClick={leave}>
        <Icon size={16} strokeWidth={1.5} aria-hidden="true" />
        <span className="text-primary-active">
          {phase === "installing" ? tr("正在安装 v{0}…", release.version)
            : active ? tr("正在下载更新 · {0}%", percent)
            : saved ? tr("已下载 v{0}", release.version) : tr("有新版本 v{0}", release.version)}
        </span>
      </Link>
      {!active && phase !== "installing" && <IconButton type="button" icon={X} label={tr("隐藏此版本的更新提示")} onClick={updates.dismiss} />}
    </div>
  );
}

export function UpdateSettings({ updates }: { updates: DesktopUpdates }) {
  const { current, release, phase, issue, percent, saved } = useSyncExternalStore(updates.subscribe, updates.read);
  const section = useRef<HTMLElement>(null);
  const location = useLocation();
  useEffect(() => {
    if (location.hash === "#desktop-update") {
      section.current?.scrollIntoView({ block: "center" });
      section.current?.focus({ preventScroll: true });
    }
  }, [location]);

  const busy = phase !== "idle";
  const installing = phase === "installing";
  const active = phase === "downloading" || phase === "cancelling";
  const status = phase === "checking" ? tr("正在检查更新…")
    : phase === "choosing" ? tr("请选择安装包保存位置")
    : active ? tr("正在下载更新 · {0}%", percent)
    : installing && release ? tr("正在安装 v{0}…", release.version)
    : saved ? tr("安装包已下载并通过校验")
    : release ? tr("有新版本 v{0}", release.version)
    : !issue && current ? tr("已是最新版本") : null;
  return (
    <section ref={section} id="desktop-update" tabIndex={-1} aria-label={tr("桌面版更新")}
      className="space-y-2 border-b border-hairline p-4 focus-visible:outline-offset-[-2px]">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-base font-semibold text-ink">
            {tr("桌面版更新")}
            {current && <span className="ml-2 text-meta font-normal text-ink-muted">{tr("当前版本 v{0}", current)}</span>}
          </h2>
          <div className="flex flex-wrap items-center gap-x-2 text-meta text-ink-muted">
            <span role="status">{status}</span>
            {release && <>
              <span>DMG · {formatBytes(release.size)}</span>
              <a className="inline-flex items-center gap-1 text-primary-active hover:underline" href={release.url} target="_blank" rel="noreferrer">
                {tr("更新说明")}<ExternalLink size={16} strokeWidth={1.5} aria-hidden="true" />
              </a>
            </>}
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {active ? (
            <Button type="button" size="sm" loading={phase === "cancelling"} onClick={updates.cancel}>
              {tr("取消下载")}
            </Button>
          ) : <>
            <Button type="button" size="sm" icon={RefreshCw} disabled={busy} loading={phase === "checking"} onClick={updates.check}>
              {tr("检查更新")}
            </Button>
            {release && <Button type="button" size="sm" icon={Download} variant={saved ? "ghost" : "secondary"}
              disabled={busy} loading={phase === "choosing"} onClick={updates.download}>
              {saved ? tr("重新下载") : tr("下载更新")}
            </Button>}
            {saved && <Button type="button" size="sm" icon={FolderOpen} variant="secondary"
              disabled={busy} loading={phase === "revealing"} onClick={updates.reveal}>
              {tr("在访达中显示")}
            </Button>}
          </>}
        </div>
      </div>
      {active && <progress className="block h-1 w-full accent-primary" aria-label={tr("下载进度")} max={100} value={percent} />}
      {issue && <p role="status" className={issue === "unpublished" || issue === "incompatible" ? "text-meta text-ink-muted" : "text-meta text-danger"}>{issueMessage(issue)}</p>}
      {saved && release && !active && <div className="flex flex-wrap items-center justify-between gap-2">
        <p id="desktop-restart-impact" className="text-meta text-ink-muted">
          {tr("将安装 v{0} 并重启 OpenFlow，正在运行的本机任务会中断。", release.version)}
        </p>
        <Button type="button" size="sm" icon={RotateCw} variant="primary" aria-describedby="desktop-restart-impact"
          disabled={busy} loading={installing} onClick={updates.install}>
          {tr("安装并重启")}
        </Button>
      </div>}
    </section>
  );
}
