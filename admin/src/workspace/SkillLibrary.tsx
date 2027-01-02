import { localizedLabels, tr } from "@/i18n";
import { useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { ArrowLeft, RefreshCw } from "lucide-react";
import { useAuth } from "@/auth";
import { api, formatDate } from "@/api";
import { Button, ErrorBanner, LoadingRows, Select } from "@/components/ui";
import type { SkillLibrary } from "@/api-types/SkillLibrary";
import { useAsync } from "@/hooks";
import type { SkillManifest } from "@/api-types/SkillManifest";
import type { SkillInstallation } from "@/api-types/SkillInstallation";
import { useWorkspace } from "./WorkspaceContext";

const path = "/v1/skill-library";
const tools: Record<string, string> = localizedLabels({ skill_view: "查看技能", read_file: "读取文件", write_file: "写入文件" });

function VersionHistory({ entry, bot, onCopy }: {
  entry: SkillInstallation;
  bot: string;
  onCopy: (manifest: SkillManifest) => void;
}) {
  const [version, select] = useState(entry.pinned);
  const release = entry.versions.find(v => v.version === version) ?? entry.versions[0];
  if (!release) return <p role="status">{tr("还没有技能版本")}</p>;
  const manifest = release.manifest;
  return <section className="up-stack">
    <div className="up-row up-spread">
      <h2>{manifest.title || manifest.name || tr("技能版本")} · {bot}</h2>
      {entry.versions.length > 1 &&
        <Select value={release.version} aria-label={tr("查看版本")} onChange={e => select(Number(e.target.value))}>
          {entry.versions.map(v => <option key={v.version} value={v.version}>
            v{v.version}{v.manifest.created_at && " · " + formatDate(v.manifest.created_at)}
          </option>)}
        </Select>}
    </div>
    {manifest.description && <p>{manifest.description}</p>}
    {manifest.content ? <>
      <details className="up-detail">
        <summary>{tr("查看 SKILL.md")}</summary>
        {manifest.tools.length > 0 &&
          <small>{tr("工具 · {0}", manifest.tools.map(name => tools[name] ?? name).join(tr("、")))}</small>}
        <pre className="up-code">{manifest.content}</pre>
      </details>
      <div><Button onClick={() => onCopy(manifest)}>{tr("复制为个人技能")}</Button></div>
    </> : <p role="status">{tr("此版本未保存技能原文")}</p>}
    {release.test_result && <details className="up-detail">
      <summary>{tr("试跑结果")}</summary>
      <pre className="up-code">{release.test_result}</pre>
    </details>}
    {entry.history.length > 0 && <details className="up-detail">
      <summary>{tr("使用记录")}</summary>
      {entry.history.map(h => <div key={h.id} className="up-row">
        <span>v{h.version}</span>
        <span>{h.turn_id ? tr("任务 ") + h.turn_id.slice(0, 8) : h.name}</span>
        <small>{formatDate(h.used_at)} · {h.digest.slice(0, 10)}</small>
      </div>)}
    </details>}
  </section>;
}

export function SkillLibraryPage({ onCopy }: { onCopy: (manifest: SkillManifest) => void }) {
  const { token } = useAuth();
  const { botNames } = useWorkspace();
  const [params] = useSearchParams();
  const list = useAsync(signal => api.get<SkillLibrary>(path, token!, undefined, signal), [token]);
  const entries = list.data?.entries ?? [];
  const current = entries.find(e => e.id === params.get("id"));
  const name = (id: string) => botNames.get(id) ?? tr("已归档助手");
  return <div className="up-page">
    <div className="up-row up-spread">
      {current ? <Link className="up-link" to="/skills?tab=templates">
        <ArrowLeft size={16} strokeWidth={1.5} />{tr("技能版本")}
      </Link> : <h2>{tr("我的版本")}</h2>}
      <button className="ws-icon" aria-label={tr("刷新技能")} onClick={list.reload}>
        <RefreshCw size={16} strokeWidth={1.5} />
      </button>
    </div>
    {list.error && <ErrorBanner message={list.error} onRetry={list.reload} />}
    {list.loading && !list.data && <LoadingRows rows={3} />}
    {list.data && (current ? (
      <VersionHistory entry={current} bot={name(current.bot_id)} key={current.id} onCopy={onCopy} />
    ) : entries.length ? entries.map(entry => {
      const latest = entry.versions[0]?.manifest;
      return <Link className="up-divider py-3" key={entry.id} to={"?tab=templates&id=" + entry.id}>
        <div className="up-row up-spread">
          <strong>{latest?.title || latest?.name || tr("技能版本")} · {name(entry.bot_id)}</strong>
          <span className="up-tag">{entry.pinned ? "v" + entry.pinned : tr("草稿")}</span>
        </div>
        {latest?.created_at && <small>{tr("{0} 个版本 · {1}", entry.versions.length, formatDate(latest.created_at))}</small>}
      </Link>;
    }) : <p role="status">{tr("还没有技能版本")}</p>)}
  </div>;
}
