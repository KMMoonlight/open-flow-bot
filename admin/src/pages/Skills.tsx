import { lazy, useMemo, useState, type FormEvent } from "react";
import { SkillMarketPanel, ImportDialog, type ImportTarget } from "./SkillMarket";
import { HubHeader } from "@/workspace/HubTabs";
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
  Textarea,
  useToast,
} from "@/components/ui";
import type { CuratorResponse, Skill, SkillSummary } from "@/types";

const SkillLibraryPage = lazy(() => import("@/workspace/SkillLibrary").then(m => ({default:m.SkillLibraryPage})));

interface SkillForm {
  name: string;
  description: string;
  content: string;
  pinned: boolean;
}

const emptyForm: SkillForm = {
  name: "",
  description: "",
  content: "",
  pinned: false,
};

export function SkillsPage() {
  const auth=useAuth();
  const token = auth.token!;
  const library=document.documentElement.dataset.app==="workspace" && auth.me?.capabilities?.some(k=>k==="skill_versions"||k==="skill_history");
  const [params, navigate] = useSearchParams();
  const { state } = useLocation();
  const seed = state?.skill as Partial<SkillForm> | undefined;
  const templates = library && (params.get("tab")==="templates" || params.has("id") || params.has("template"));
  const personal = !templates && params.get("tab")==="personal";
  const installed = params.get("tab")==="installed";
  const [target,setTarget]=useState<ImportTarget>();
  const [marketRevision,refreshMarket]=useState(0);
  const toast = useToast();
  const [editingName, setEditingName] = useState<string | null>(null);
  const [creating, setCreating] = useState(Boolean(seed));
  const [viewing, setViewing] = useState<Skill | null>(null);
  const [form, setForm] = useState<SkillForm>({ ...emptyForm, ...seed });
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<SkillSummary | null>(null);
  useDocumentTitle("技能");

  const needsPersonal = Boolean(personal || templates || seed);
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
    setFormError(null);
    setBusy(true);
    try {
      const skill = await api.get<Skill>(
        `/v1/skills/${encodeURIComponent(name)}`,
        token,
      );
      setForm({
        name: skill.name,
        description: skill.description,
        content: skill.content,
        pinned: skill.pinned,
      });
      setEditingName(name);
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setFormError(null);
    if (!form.name.trim() || !form.content.trim()) {
      setFormError("请填写名称和内容");
      return;
    }
    if (!editingName && (!skills.data || skills.data.some(s => s.name === form.name.trim()))) {
      setFormError(skills.data ? "该名称已有技能，请换个名称" : "请在技能列表加载后重试");
      return;
    }
    setBusy(true);
    try {
      await api.post("/v1/skills", token, {
        name: form.name.trim(),
        description: form.description,
        content: form.content,
        pinned: form.pinned,
      });
      toast.push(editingName ? "技能已更新" : "技能已创建");
      if (templates || seed) navigate({tab:"personal"}, { replace: true, state: null });
      setEditingName(null);
      setCreating(false);
      setForm(emptyForm);
      skills.reload();
      curator.reload();
    } catch (caught) {
      setFormError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function archive(skill: SkillSummary) {
    try {
      await api.post(`/v1/skills/${encodeURIComponent(skill.name)}/archive`, token);
      toast.push("技能已归档");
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
      toast.push("技能已删除");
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
    setForm(emptyForm);
    setFormError(null);
    setCreating(true);
  }

  return (
    <div className="animate-fade-up">
      <HubHeader
        group="library"
        title="技能"
        actions={personal || templates ?
          <Button variant="primary" icon={Plus} onClick={openCreate}>新建技能</Button> :
          <>
            <Button icon={GitBranch} onClick={()=>setTarget({source:""})}>从 GitHub 安装</Button>
            <Button icon={Upload} onClick={()=>setTarget({source:"local"})}>从本地安装</Button>
          </>
        }
      />
      <nav aria-label="技能管理" className="ui-tabs-underline skill-tabs mb-4">
        <Link to="/skills" aria-current={!templates && !personal && !installed ? "page" : undefined}>技能市场</Link>
        <Link to="/skills?tab=installed" aria-current={installed ? "page" : undefined}>已安装</Link>
        <Link to="/skills?tab=personal" aria-current={personal ? "page" : undefined}>个人技能</Link>
        {library && <Link to="/skills?tab=templates" aria-current={templates ? "page" : undefined}>模板与版本</Link>}
      </nav>
      {target && <ImportDialog target={target} close={()=>setTarget(undefined)} done={item=>{
        setTarget(undefined);
        toast.push("已安装 "+item.package.name);
        refreshMarket(n=>n+1);
        navigate({tab:"installed"});
      }}/>}
      {templates ? <SkillLibraryPage onCopy={m => {
        setForm({ ...emptyForm, name:m.name, description:m.description, content:m.content.replace(/^---\n[\s\S]*?\n---\n/, "").trim() });
        setFormError(null);
        setCreating(true);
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
            title="添加第一个技能"
            action={
              <Button variant="primary" icon={Plus} onClick={openCreate}>
                新建技能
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
                  <th>技能</th>
                  <th className="hidden md:table-cell">使用</th>
                  <th className="hidden lg:table-cell">更新时间</th>
                  <th className="w-[170px] text-right">操作</th>
                </tr>
              </thead>
              <tbody>
                {skills.data.map((skill) => {
                  const stats = curatorByName.get(skill.name);
                  const suggested = stats?.suggested_action;
                  return (
                    <tr key={skill.name}>
                      <td data-label="技能" className="ws-skill-title">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="font-medium text-ink">{skill.name}</span>
                          {skill.pinned ? (
                            <Pin size={16} strokeWidth={1.5} className="text-ink-faint" />
                          ) : null}
                          {suggested === "review" ? (
                            <Badge tone="orange">待核对</Badge>
                          ) : suggested === "archive" ? (
                            <Badge tone="red">建议归档</Badge>
                          ) : null}
                        </div>
                        {skill.description ? (
                          <div className="line-clamp-1 text-[12px] text-ink-faint">
                            {skill.description}
                          </div>
                        ) : null}
                      </td>
                      <td data-label="使用" className="hidden whitespace-nowrap text-[12px] text-ink-muted md:table-cell">
                        {stats ? (
                          <>
                            {stats.use_count} 次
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
                      <td data-label="更新时间" className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                        {formatDate(skill.updated_at)}
                      </td>
                      <td data-label="操作">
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
                            查看
                          </button>
                          <button
                            type="button"
                            onClick={() => loadForEdit(skill.name)}
                            className="btn btn-ghost h-8 w-8 p-0"
                            title="编辑"
                          >
                            <Pencil size={16} strokeWidth={1.5} />
                          </button>
                          <button
                            type="button"
                            onClick={() => archive(skill)}
                            className="btn btn-ghost h-8 w-8 p-0"
                            title="归档"
                          >
                            <Archive size={16} strokeWidth={1.5} />
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(skill)}
                            className="btn btn-ghost h-8 w-8 p-0 text-ink-faint"
                            title="删除"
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

      <Modal
        open={creating || Boolean(editingName)}
        onClose={() => {
          setCreating(false);
          if (seed) navigate({}, {replace:true,state:null});
          setEditingName(null);
        }}
        title={editingName ? "编辑技能" : "新建技能"}
        width="max-w-3xl"
        footer={
          <>
            <Button
              variant="ghost"
              onClick={() => {
                setCreating(false);
                if (seed) navigate({}, {replace:true,state:null});
                setEditingName(null);
              }}
              disabled={busy}
            >
              取消
            </Button>
            <Button variant="primary" onClick={save} loading={busy} type="submit">
              {editingName ? "保存更改" : "创建技能"}
            </Button>
          </>
        }
      >
        <form onSubmit={save} className="space-y-3">
          <Field label="名称">
            <Input
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              placeholder="research-digest"
              disabled={Boolean(editingName)}
              data-autofocus={!editingName || undefined}
              required
            />
          </Field>
          <Field label="描述">
            <Input
              value={form.description}
              onChange={(event) =>
                setForm({ ...form, description: event.target.value })
              }
              placeholder="何时使用这个技能，以及它能做什么"
            />
          </Field>
          <Field label="SKILL.md 内容">
            <Textarea
              value={form.content}
              onChange={(event) =>
                setForm({ ...form, content: event.target.value })
              }
              placeholder={"# Research digest\n\n1. 搜索最近更新…\n2. 汇总为要点…"}
              className="h-[clamp(140px,28dvh,252px)] font-mono text-[13px]"
              required
            />
          </Field>
          <label className="flex items-center gap-2 text-[12px] text-ink-muted">
            <input
              type="checkbox"
              checked={form.pinned}
              onChange={(event) =>
                setForm({ ...form, pinned: event.target.checked })
              }
              className="accent-[var(--color-primary)]"
            />
            固定此技能
          </label>
          {formError ? <ErrorBanner message={formError} /> : null}
        </form>
      </Modal>

      <Modal
        open={Boolean(viewing)}
        onClose={() => setViewing(null)}
        title={viewing?.name ?? "技能"}
        width="max-w-3xl"
        footer={
          <Button variant="utility" onClick={() => setViewing(null)}>
            关闭
          </Button>
        }
      >
        <div className="mb-2 flex flex-wrap items-center gap-2">
          {viewing?.pinned ? <Badge tone="blue">已固定</Badge> : null}
          {viewing?.updated_at ? (
            <span className="text-[12px] text-ink-faint">
              更新于 {formatDate(viewing.updated_at)}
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
        title="删除技能？"
        message={
          <>
            技能 <strong className="font-semibold text-ink">{deleteTarget?.name}</strong>{" "}
            的 SKILL.md 会被永久删除。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}
