import { useMemo, useState, type FormEvent } from "react";
import {
  Archive,
  Eye,
  Pencil,
  Pin,
  Plus,
  Puzzle,
  Trash2,
} from "lucide-react";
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
  PageHeader,
  Textarea,
  useToast,
} from "@/components/ui";
import type { CuratorResponse, Skill, SkillSummary } from "@/types";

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
  const token = useAuth().token!;
  const toast = useToast();
  const [editingName, setEditingName] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [viewing, setViewing] = useState<Skill | null>(null);
  const [form, setForm] = useState<SkillForm>(emptyForm);
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<SkillSummary | null>(null);
  useDocumentTitle("技能");

  const skills = useAsync(
    () => api.get<SkillSummary[]>("/v1/skills", token),
    [token],
  );
  const curator = useAsync(
    () => api.get<CuratorResponse>("/v1/skills/curator", token),
    [token],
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
      setFormError("名称和内容不能为空");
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
      <PageHeader
        eyebrow="Knowledge & tools"
        title="技能"
        description="SKILL.md 技能会进入 system prompt 索引，模型可按需读取 references。"
        actions={
          <Button variant="primary" icon={Plus} onClick={openCreate}>
            新建技能
          </Button>
        }
      />

      <div className="mb-4 flex flex-wrap items-center gap-2 text-[12px] text-ink-faint">
        <Badge tone="neutral">{skills.data?.length ?? 0} 个技能</Badge>
        <Badge tone="orange">
          {curator.data?.skills.filter((skill) => skill.suggested_action === "review")
            .length ?? 0}{" "}
          个待复查
        </Badge>
        <Badge tone="red">
          {curator.data?.skills.filter((skill) => skill.suggested_action === "archive")
            .length ?? 0}{" "}
          个建议归档
        </Badge>
        <span className="ml-auto">
          14 天复查 · 30 天建议归档（curator）
        </span>
      </div>

      {skills.error ? (
        <ErrorBanner message={skills.error} onRetry={skills.reload} />
      ) : skills.loading ? (
        <Card>
          <LoadingRows rows={6} columns={3} />
        </Card>
      ) : !skills.data?.length ? (
        <Card>
          <EmptyState
            icon={Puzzle}
            title="还没有技能"
            description="创建一个 SKILL.md，让模型获得可复用的领域知识与流程。"
            action={
              <Button variant="primary" icon={Plus} onClick={openCreate}>
                新建技能
              </Button>
            }
          />
        </Card>
      ) : (
        <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
          {skills.data.map((skill, index) => {
            const stats = curatorByName.get(skill.name);
            const suggested = stats?.suggested_action;
            return (
              <Card
                key={skill.name}
                className="flex flex-col p-4 transition-shadow hover:shadow-soft"
              >
                <div className="flex items-start gap-2.5">
                  <span
                    className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg"
                    style={{
                      background:
                        index % 3 === 0
                          ? "#f5edfd"
                          : index % 3 === 1
                            ? "#e9f7ec"
                            : "#eaf4fd",
                    }}
                  >
                    <Puzzle
                      size={15}
                      className={
                        index % 3 === 0
                          ? "text-[#5b2c86]"
                          : index % 3 === 1
                            ? "text-[#14752a]"
                            : "text-primary"
                      }
                    />
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="truncate font-semibold text-ink">
                        {skill.name}
                      </span>
                      {skill.pinned ? (
                        <Pin size={12} className="shrink-0 text-ink-faint" />
                      ) : null}
                      {suggested === "review" ? (
                        <Badge tone="orange">review</Badge>
                      ) : suggested === "archive" ? (
                        <Badge tone="red">archive</Badge>
                      ) : null}
                    </div>
                    <p className="mt-1 line-clamp-2 min-h-[2.4em] text-[12.5px] leading-relaxed text-ink-muted">
                      {skill.description || "没有描述"}
                    </p>
                  </div>
                </div>

                <div className="mt-3 flex flex-wrap items-center gap-1.5 text-[11px] text-ink-faint">
                  <span>更新于 {formatDate(skill.updated_at)}</span>
                  {stats ? (
                    <>
                      <span>·</span>
                      <span>使用 {stats.use_count} 次</span>
                      {stats.last_used_at ? (
                        <>
                          <span>·</span>
                          <span>{formatRelative(stats.last_used_at)}</span>
                        </>
                      ) : null}
                    </>
                  ) : null}
                </div>

                <div className="mt-3 flex items-center justify-between border-t border-hairline pt-2.5">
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
                    className="btn btn-ghost h-8 gap-1 px-2 text-[12px]"
                  >
                    <Eye size={13} />
                    查看
                  </button>
                  <div className="flex items-center gap-0.5">
                    <button
                      type="button"
                      onClick={() => loadForEdit(skill.name)}
                      className="btn btn-ghost h-8 w-8 p-0"
                      title="编辑"
                    >
                      <Pencil size={13} />
                    </button>
                    <button
                      type="button"
                      onClick={() => archive(skill)}
                      className="btn btn-ghost h-8 w-8 p-0"
                      title="归档"
                    >
                      <Archive size={13} />
                    </button>
                    <button
                      type="button"
                      onClick={() => setDeleteTarget(skill)}
                      className="btn btn-ghost h-8 w-8 p-0 text-ink-faint"
                      title="删除"
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                </div>
              </Card>
            );
          })}
        </div>
      )}

      <Modal
        open={creating || Boolean(editingName)}
        onClose={() => {
          setCreating(false);
          setEditingName(null);
        }}
        title={editingName ? "编辑技能" : "新建技能"}
        description="内容会写成 SKILL.md；可以用 Markdown 描述流程与约束。"
        width="max-w-3xl"
        footer={
          <>
            <Button
              variant="ghost"
              onClick={() => {
                setCreating(false);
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
        <form onSubmit={save} className="space-y-4">
          <Field label="名称" hint="用作目录名，保存后不可重命名。">
            <Input
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              placeholder="research-digest"
              disabled={Boolean(editingName)}
              autoFocus={!editingName}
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
              className="min-h-[320px] font-mono text-[12.5px]"
              required
            />
          </Field>
          <label className="flex items-center gap-2 text-[13px] text-ink-muted">
            <input
              type="checkbox"
              checked={form.pinned}
              onChange={(event) =>
                setForm({ ...form, pinned: event.target.checked })
              }
              className="accent-[var(--color-primary)]"
            />
            固定此技能（curator 不会建议归档）
          </label>
          {formError ? <ErrorBanner message={formError} /> : null}
        </form>
      </Modal>

      <Modal
        open={Boolean(viewing)}
        onClose={() => setViewing(null)}
        title={viewing?.name ?? "技能"}
        description={viewing?.description}
        width="max-w-3xl"
        footer={
          <Button variant="utility" onClick={() => setViewing(null)}>
            关闭
          </Button>
        }
      >
        <div className="mb-3 flex flex-wrap items-center gap-2">
          {viewing?.pinned ? <Badge tone="blue">pinned</Badge> : null}
          <Badge tone="neutral">SKILL.md</Badge>
          {viewing?.updated_at ? (
            <span className="text-[11px] text-ink-faint">
              更新于 {formatDate(viewing.updated_at)}
            </span>
          ) : null}
        </div>
        <pre className="max-h-[55vh] overflow-auto whitespace-pre-wrap rounded-lg border border-hairline bg-canvas p-4 text-[12.5px] leading-relaxed text-ink-secondary">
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
            的 SKILL.md 会被永久删除。归档会保留文件但移出技能索引。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}
