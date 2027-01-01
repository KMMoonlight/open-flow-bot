import { tr } from "@/i18n";
import { lazy, useMemo, useState } from "react";
import { SkillEditor } from "./SkillEditor";
import type { SkillForm } from "./skillDocument";
import { SkillMarketPanel, ImportDialog, type ImportTarget } from "./SkillMarket";
import {
  Archive,
  Eye,
  GitBranch,
  Upload,
  Pencil,
  Pin,
  Plus,
  Puzzle,
  Trash2,
} from "lucide-react";
import { Link, useLocation, useSearchParams } from "react-router-dom";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate, formatRelative } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  PageHeader,
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  LoadingRows,
  Modal,
  useToast,
} from "@/components/ui";
import type { CuratorResponse, Skill, SkillSummary } from "@/types";

const SkillLibraryPage = lazy(() => import("@/workspace/SkillLibrary").then(m => ({default:m.SkillLibraryPage})));

const emptyForm: SkillForm = {
  name: "",
  description: "",
  content: "",
  pinned: false,
};

export function SkillsPage() {
  const auth=useAuth();
  const token = auth.token!;
  const library=document.documentElement.dataset.app==="workspace" && auth.me?.capabilities?.includes("skill_history");
  const [params, navigate] = useSearchParams();
  const { state } = useLocation();
  const seed = state?.skill as Partial<SkillForm> | undefined;
  const versions = library && (params.get("tab")==="templates" || params.has("id") || params.has("template"));
  const personal = !versions && params.get("tab")==="personal";
  const installed = params.get("tab")==="installed";
  const [target,setTarget]=useState<ImportTarget>();
  const [marketRevision,refreshMarket]=useState(0);
  const toast = useToast();
  const [editor, setEditor] = useState<{ initial: SkillForm; editing: boolean } | null>(
    seed ? { initial: { ...emptyForm, ...seed }, editing: false } : null
  );
  const [viewing, setViewing] = useState<Skill | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<SkillSummary | null>(null);
  useDocumentTitle(tr("技能"));

  const needsPersonal = Boolean(personal || versions || seed);
  const skills = useAsync(
    signal => needsPersonal ? api.get<SkillSummary[]>("/v1/skills", token, {personal:true},signal) : Promise.resolve(null),
    [token,needsPersonal],
  );
  const curator = useAsync(
    signal => personal ? api.get<CuratorResponse>("/v1/skills/curator", token,undefined,signal) : Promise.resolve(null),
    [token,personal],
  );

  const curatorByName = useMemo(() => {
    const map = new Map<string, CuratorResponse["skills"][number]>();
    for (const item of curator.data?.skills ?? []) map.set(item.name, item);
    return map;
  }, [curator.data]);

  async function loadForEdit(name: string) {
    setBusy(true);
    try {
      const skill = await api.get<Skill>(
        `/v1/skills/${encodeURIComponent(name)}`,
        token,
      );
      setEditor({ initial: skill, editing: true });
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  async function archive(skill: SkillSummary) {
    try {
      await api.post(`/v1/skills/${encodeURIComponent(skill.name)}/archive`, token);
      toast.push(tr("技能已归档"));
      skills.reload();
      curator.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  async function remove() {
    if (!deleteTarget) return;
    setBusy(true);
    try {
      await api.delete(`/v1/skills/${encodeURIComponent(deleteTarget.name)}`, token);
      toast.push(tr("技能已删除"));
      setDeleteTarget(null);
      skills.reload();
      curator.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  function openCreate() {
    setEditor({ initial: emptyForm, editing: false });
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title={tr("技能")}
        actions={personal || versions ?
          <Button variant="primary" icon={Plus} onClick={openCreate}>{tr("新建技能")}</Button> :
          <>
            <Button icon={GitBranch} onClick={()=>setTarget({source:""})}>{tr("从 GitHub 安装")}</Button>
            <Button icon={Upload} onClick={()=>setTarget({source:"local"})}>{tr("从本地安装")}</Button>
          </>
        }
      />
      <nav aria-label={tr("技能管理")} className="ui-tabs-underline skill-tabs mb-4">
        <Link to="/skills" aria-current={!versions && !personal && !installed ? "page" : undefined}>{tr("技能市场")}</Link>
        <Link to="/skills?tab=installed" aria-current={installed ? "page" : undefined}>{tr("已安装")}</Link>
        <Link to="/skills?tab=personal" aria-current={personal ? "page" : undefined}>{tr("个人技能")}</Link>
        {library && <Link to="/skills?tab=templates" aria-current={versions ? "page" : undefined}>{tr("技能版本")}</Link>}
      </nav>
      {personal && <p className="mb-4 text-action text-ink-muted">{tr("在对话中也能创建技能，试试说「帮我把上面的流程整理成一个技能」。")}</p>}
      {target && <ImportDialog target={target} close={()=>setTarget(undefined)} done={item=>{
        setTarget(undefined);
        toast.push(tr("已安装 ")+item.package.name);
        refreshMarket(n=>n+1);
        navigate({tab:"installed"});
      }}/>}
      {versions ? <SkillLibraryPage onCopy={m => {
        setEditor({ initial: { ...emptyForm, name:m.name, description:m.description, content:m.content.replace(/^---\n[\s\S]*?\n---\n/, "").trim() }, editing: false });
      }}/> : !personal ? <SkillMarketPanel installed={installed} key={String(installed)+marketRevision}/> : skills.error ? (
        <ErrorBanner message={skills.error} onRetry={skills.reload} />
      ) : skills.loading ? (
        <Card>
          <LoadingRows rows={6} columns={3} />
        </Card>
      ) : !skills.data?.length ? (
        <Card>
          <EmptyState
            icon={Puzzle}
            title={tr("添加第一个技能")}
            action={
              <Button variant="primary" icon={Plus} onClick={openCreate}>
                {tr("新建技能")}
              </Button>
            }
          />
        </Card>
      ) : (
        <Card className="overflow-hidden">
          <div className="overflow-x-auto">
            <table className="table-shell mobile-cards">
              <thead>
                <tr>
                  <th>{tr("技能")}</th>
                  <th className="hidden md:table-cell">{tr("使用")}</th>
                  <th className="hidden lg:table-cell">{tr("更新时间")}</th>
                  <th className="w-[170px] text-right">{tr("操作")}</th>
                </tr>
              </thead>
              <tbody>
                {skills.data.map((skill) => {
                  const stats = curatorByName.get(skill.name);
                  const suggested = stats?.suggested_action;
                  return (
                    <tr key={skill.name}>
                      <td data-label={tr("技能")} className="ws-skill-title">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="font-medium text-ink">{skill.name}</span>
                          {skill.pinned ? (
                            <Pin size={16} strokeWidth={1.5} className="text-ink-faint" />
                          ) : null}
                          {suggested === "review" ? (
                            <Badge tone="orange">{tr("待核对")}</Badge>
                          ) : suggested === "archive" ? (
                            <Badge tone="red">{tr("建议归档")}</Badge>
                          ) : null}
                        </div>
                        {skill.description ? (
                          <div className="line-clamp-1 text-[12px] text-ink-faint">
                            {skill.description}
                          </div>
                        ) : null}
                      </td>
                      <td data-label={tr("使用")} className="hidden whitespace-nowrap text-[12px] text-ink-muted md:table-cell">
                        {stats ? (
                          <>
                            {tr("{0} 次", stats.use_count)}
                            {stats.last_used_at ? (
                              <span className="text-ink-faint">
                                {" "}
                                · {formatRelative(stats.last_used_at)}
                              </span>
                            ) : null}
                          </>
                        ) : (
                          "—"
                        )}
                      </td>
                      <td data-label={tr("更新时间")} className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatDate(skill.updated_at)}
                      </td>
                      <td data-label={tr("操作")}>
                        <div className="flex items-center justify-end gap-1">
                          <button
                            type="button"
                            onClick={async () => {
                              try {
                                const skillDetail = await api.get<Skill>(
                                  `/v1/skills/${encodeURIComponent(skill.name)}`,
                                  token,
                                );
                                setViewing(skillDetail);
                              } catch (caught) {
                                toast.push(errorMessage(caught), "error");
                              }
                            }}
                            className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                          >
                            <Eye size={16} strokeWidth={1.5} />
                            {tr("查看")}
                          </button>
                          <button
                            type="button"
                            onClick={() => loadForEdit(skill.name)}
                            className="btn btn-ghost h-8 w-8 p-0"
                            title={tr("编辑")}
                          >
                            <Pencil size={16} strokeWidth={1.5} />
                          </button>
                          <button
                            type="button"
                            onClick={() => archive(skill)}
                            className="btn btn-ghost h-8 w-8 p-0"
                            title={tr("归档")}
                          >
                            <Archive size={16} strokeWidth={1.5} />
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(skill)}
                            className="btn btn-ghost h-8 w-8 p-0 text-ink-faint"
                            title={tr("删除")}
                          >
                            <Trash2 size={16} strokeWidth={1.5} />
                          </button>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </Card>
      )}

      {editor && <SkillEditor
        {...editor}
        existing={skills.data ?? []}
        token={token}
        close={() => {
          setEditor(null);
          if (seed) navigate({}, {replace:true,state:null});
        }}
        saved={() => {
          toast.push(editor.editing ? tr("技能已更新") : tr("技能已创建"));
          setEditor(null);
          if (versions || seed) navigate({tab:"personal"}, { replace: true, state: null });
          skills.reload();
          curator.reload();
        }}
      />}

      <Modal
        open={Boolean(viewing)}
        onClose={() => setViewing(null)}
        title={viewing?.name ?? tr("技能")}
        width="max-w-3xl"
        footer={
          <Button variant="utility" onClick={() => setViewing(null)}>
            {tr("关闭")}
          </Button>
        }
      >
        <div className="mb-2 flex flex-wrap items-center gap-2">
          {viewing?.pinned ? <Badge tone="blue">{tr("已固定")}</Badge> : null}
          {viewing?.updated_at ? (
            <span className="text-[12px] text-ink-faint">
              {tr("更新于 {0}", formatDate(viewing.updated_at))}
            </span>
          ) : null}
        </div>
        <pre className="max-h-[55vh] overflow-auto whitespace-pre-wrap rounded border border-hairline bg-canvas p-3 text-[12px] leading-relaxed text-ink-secondary">
          {viewing?.content}
        </pre>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={remove}
        title={tr("删除技能？")}
        message={
          <>
            {tr("技能 ")}<strong className="font-semibold text-ink">{deleteTarget?.name}</strong>{" "}
            {tr("的 SKILL.md 会被永久删除。")}
          </>
        }
        confirmLabel={tr("删除")}
        danger
        loading={busy}
      />
    </div>
  );
}
