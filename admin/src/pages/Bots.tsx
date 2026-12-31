import { useBotNames } from "@/workspace/useBotNames";
import { EmptyIllustration } from "@/components/EmptyIllustration";
import { useMemo, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { ModelImpact } from "@/workspace/ModelImpact";
import type {ModelMenu} from "@/api-types/ModelMenu";
import { BotAvatar, botName } from "@/workspace/BotAvatar";
import {
  Archive,
  ArchiveRestore,
  ArrowUpRight,
  Bot as BotIcon,
  Pencil,
  Plus,
  Search,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage } from "@/api";
import { invalidate, useAsync, useDocumentTitle } from "@/hooks";
import {
  Button,
  Card,
  ConfirmDialog,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
  PageHeader,
  Select,
  Textarea,
  useToast,
} from "@/components/ui";
import type { Bot, BotCreate } from "@/types";

interface FormState {
  name: string;
  description: string;
  model: string;
  provider:string;
  system_prompt: string;
}

const emptyForm: FormState = {
  name: "",
  description: "",
  model: "",
  provider:"",
  system_prompt: "",
};

function currentModel(bot:Bot){
  return typeof bot.settings.model==="string"?bot.settings.model:bot.model??"";
}
function provider(bot:Bot){
  return typeof bot.settings.model_provider==="string"?bot.settings.model_provider:"";
}
const BOT_TEMPLATES = [
  {
    label: "代码协作",
    name: "代码协作助手",
    description: "负责阅读仓库、定位问题、编写改动并核对测试结果",
    system_prompt: "先阅读相关文件再提出修改方案。给出具体文件路径和改动要点，修改后运行受影响测试并汇报实际结果。",
  },
  {
    label: "资料研究",
    name: "资料研究助手",
    description: "负责检索多源资料、核对事实并输出结构化结论",
    system_prompt: "区分事实、推断与待核对项，重要结论附来源或依据，优先使用分点与表格呈现对比。",
  },
  {
    label: "文档撰写",
    name: "文档撰写助手",
    description: "负责整理纪要、润色周报与起草方案文档",
    system_prompt: "行文简洁直接，结论先行，使用清晰的小标题与要点列表，去掉套话与空洞形容词。",
  },
  {
    label: "定时巡检",
    name: "巡检摘要助手",
    description: "负责定期汇总任务状态、异常与待处理事项",
    system_prompt: "每次巡检先列出需要人工处理的异常与阻塞项，再附简要正常进展与下一步建议。",
  },
];

export function BotsPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const [query, setQuery] = useState("");
  const [showArchived, setShowArchived] = useState(false);
  const [editing, setEditing] = useState<Bot | null>(null);
  const [creating, setCreating] = useState(false);
  const [form, setForm] = useState<FormState>(emptyForm);
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [archiveTarget, setArchiveTarget] = useState<Bot | null>(null);
  useDocumentTitle("助手");

  const bots = useAsync(
    (signal) =>
      api.get<Bot[]>("/v1/bots", token, {
        include_archived: showArchived ? "true" : undefined,
      }, signal),
    [token, showArchived], "bots",
  );

  const botNames = useBotNames(bots.data);
  const visible = useMemo(() => {
    const term = query.trim().toLowerCase();
    return (bots.data ?? []).filter((bot) => {
      if (!showArchived && bot.archived_at) return false;
      if (!term) return true;
      return (
        botName(bot, botNames).toLowerCase().includes(term) ||
        bot.description.toLowerCase().includes(term) ||
        currentModel(bot).toLowerCase().includes(term)
      );
    });
  }, [bots.data, botNames, query, showArchived]);

  const menu=useAsync(signal=>editing||creating?
    api.get<ModelMenu>("/v1/model-choices",token,{bot_id:editing?.id},signal):Promise.resolve(null),[token,editing?.id,creating]);
  const modelChanged=!!editing&&(form.model!==currentModel(editing)||form.provider!==provider(editing));
  const matches=menu.data?.options.find(c=>c.model===form.model&&c.provider===(form.provider||menu.data?.follow?.provider));
  const custom=form.provider==="custom";
  const hasArchived = (bots.data ?? []).some((bot) => Boolean(bot.archived_at));

  function openCreate() {
    setForm(emptyForm);
    setFormError(null);
    setCreating(true);
  }

  function openEdit(bot: Bot) {
    setForm({
      name: bot.name,
      description: bot.description,
      model: currentModel(bot),
      provider:provider(bot),
      system_prompt: bot.system_prompt,
    });
    setFormError(null);
    setEditing(bot);
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setFormError(null);
    if (!form.name.trim()) {
      setFormError("请输入名称");
      return;
    }
    const model = form.model.trim();
    if(custom&&!model){
      setFormError("填写模型名称，或选择跟随账号偏好");
      return;
    }
    setBusy(true);
    const payload: BotCreate = {
      name: form.name.trim(),
      description: form.description.trim(),
      ...(modelChanged||!editing&&model?{model,model_provider:model&&!custom?form.provider:""}:{}),
      system_prompt: form.system_prompt,
    };
    try {
      if (editing) {
        await api.patch<Bot>(`/v1/bots/${editing.id}`, token, payload);
        toast.push("助手已更新");
      } else {
        await api.post<Bot>("/v1/bots", token, payload);
        toast.push("助手已创建");
      }
      setEditing(null);
      setCreating(false);
      invalidate("bots");
    } catch (caught) {
      setFormError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function archive() {
    if (!archiveTarget) return;
    setBusy(true);
    try {
      await api.delete(`/v1/bots/${archiveTarget.id}`, token);
      toast.push("助手已归档");
      setArchiveTarget(null);
      invalidate("bots");
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  async function restore(bot: Bot) {
    try {
      await api.post(`/v1/bots/${bot.id}/restore`, token);
      toast.push("助手已恢复");
      invalidate("bots");
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="助手"
        actions={
          <Button variant="primary" icon={Plus} onClick={openCreate}>
            新建助手
          </Button>
        }
      />

      <div className="mb-2 flex flex-wrap items-center gap-2">
        <div className="relative min-w-[200px] flex-1 sm:max-w-xs">
          <Search
            size={16} strokeWidth={1.5}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="搜索助手"
            className="pl-8"
          />
        </div>
        {(hasArchived || showArchived) && (
          <label className="flex cursor-pointer items-center gap-2 rounded-lg border border-hairline bg-surface px-2 py-1 text-[12px] text-ink-muted">
            <input
              type="checkbox"
              checked={showArchived}
              onChange={(event) => setShowArchived(event.target.checked)}
              className="accent-[var(--color-primary)]"
            />
            显示已归档
          </label>
        )}
      </div>

      {bots.error ? (
        <ErrorBanner message={bots.error} onRetry={bots.reload} />
      ) : bots.loading ? (
        <Card>
          <LoadingRows rows={5} columns={3} />
        </Card>
      ) : visible.length === 0 ? (
        <Card>
          <div className="flex flex-col items-center justify-center px-6 py-10 text-center">
            {!bots.data?.length ? (
              <EmptyIllustration kind="chat" />
            ) : (
              <span className="mb-3 flex h-10 w-10 items-center justify-center rounded-lg border border-hairline bg-canvas">
                <BotIcon size={18} strokeWidth={1.5} className="text-ink-muted" />
              </span>
            )}
            <div className="text-body font-semibold text-ink">
              {bots.data?.length ? "换个关键词查找助手" : "创建第一个助手"}
            </div>
            {!bots.data?.length ? (
              <div className="mt-4">
                <Button variant="primary" icon={Plus} onClick={openCreate}>
                  新建助手
                </Button>
              </div>
            ) : null}
          </div>
        </Card>
      ) : (
        <div className="ws-bot-cards">
          {visible.map((bot) => <article className="ws-bot-card" key={bot.id}>
            <div className="ws-bot-card-top">
              <BotAvatar bot={bot} size="lg" />
              <div className="ws-bot-card-meta">
                <h2>{botName(bot, botNames)}</h2>
                <span>{bot.archived_at ? "已归档" : currentModel(bot) || "跟随账号偏好"}</span>
              </div>
              <div className="ws-bot-card-tools">
                <button type="button" onClick={() => openEdit(bot)} className="ws-icon" aria-label={`编辑 ${botName(bot, botNames)}`} title="编辑助手"><Pencil size={16} strokeWidth={1.5} /></button>
                {bot.archived_at ? <button type="button" onClick={() => restore(bot)} className="ws-icon" aria-label={`恢复 ${botName(bot, botNames)}`} title="恢复"><ArchiveRestore size={16} strokeWidth={1.5} /></button> : <button type="button" onClick={() => setArchiveTarget(bot)} className="ws-icon" aria-label={`归档 ${botName(bot, botNames)}`} title="归档"><Archive size={16} strokeWidth={1.5} /></button>}
              </div>
            </div>
            {bot.description.trim() ? <p>{bot.description}</p> : null}
            {!bot.archived_at && (
              <div className="ws-bot-card-actions">
                <Link to={`/?bot=${bot.id}`} className="ws-bot-card-chat">
                  <span>开始对话</span>
                  <ArrowUpRight size={16} strokeWidth={1.5} />
                </Link>
              </div>
            )}
          </article>)}
        </div>
      )}

      <Modal
        open={creating || Boolean(editing)}
        onClose={() => {
          setCreating(false);
          setEditing(null);
        }}
        title={editing ? `编辑助手 · ${botName(editing, botNames)}` : "新建助手"}
        footer={
          <>
            <Button
              variant="ghost"
              onClick={() => {
                setCreating(false);
                setEditing(null);
              }}
              disabled={busy}
            >
              取消
            </Button>
            <Button variant="primary" onClick={save} loading={busy} type="submit">
              {editing ? "保存更改" : "创建助手"}
            </Button>
          </>
        }
      >
        <form onSubmit={save} className="space-y-3">
          {!editing && (
            <div>
              <div className="mb-2 text-[12px] text-ink-muted">从模板快速填写</div>
              <div className="flex flex-wrap gap-2">
                {BOT_TEMPLATES.map((tpl) => (
                  <button
                    key={tpl.label}
                    type="button"
                    onClick={() =>
                      setForm((current) => ({
                        ...current,
                        name: tpl.name,
                        description: tpl.description,
                        system_prompt: tpl.system_prompt,
                      }))
                    }
                    className="rounded-lg border border-hairline bg-canvas px-3 py-1 text-[12px] font-medium text-ink-secondary transition-colors hover:border-hairline-strong hover:text-ink"
                  >
                    {tpl.label}
                  </button>
                ))}
              </div>
            </div>
          )}
          <Field label="名称">
            <Input
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              placeholder="Researcher"
              maxLength={80}
              autoFocus
              required
            />
          </Field>
          <Field label="描述">
            <Input
              value={form.description}
              onChange={(event) =>
                setForm({ ...form, description: event.target.value })
              }
              placeholder="负责资料检索与整理"
            />
          </Field>
          <Field label="助手默认模型">
            <Select aria-label="助手默认模型" value={custom?"custom":matches?matches.provider+"/"+matches.model:form.model||form.provider?"current":""}
              onChange={e=>{
                const option=menu.data?.options.find(c=>c.provider+"/"+c.model===e.target.value);
                if(e.target.value==="current")return;
                setForm({...form,model:option?.model??"",provider:option?.provider??e.target.value});
              }}>
              <option value="">跟随账号偏好</option>
              {!matches&&!custom&&(form.model||form.provider)&&<option value="current">{form.provider?form.provider+" / ":""}{form.model||"服务默认模型"}</option>}
              {menu.data?.options.map(c=><option key={c.provider+"/"+c.model} value={c.provider+"/"+c.model}>{c.provider} / {c.model}</option>)}
              <option value="custom">手动指定模型</option>
            </Select>
          </Field>
          {custom&&<Input aria-label="自定义模型" value={form.model} onChange={e=>setForm({...form,model:e.target.value})} placeholder="填写账号服务中的模型名称" maxLength={200}/>}
          {menu.error&&<ErrorBanner message={menu.error} onRetry={menu.reload}/>}
          {editing&&modelChanged&&<ModelImpact bot={editing.id}/>}
          <Field label="System prompt">
            <Textarea
              value={form.system_prompt}
              onChange={(event) =>
                setForm({ ...form, system_prompt: event.target.value })
              }
              placeholder="You are a helpful research assistant…"
              className="min-h-32"
            />
          </Field>
          {formError ? <ErrorBanner message={formError} /> : null}
        </form>
      </Modal>

      <ConfirmDialog
        open={Boolean(archiveTarget)}
        onClose={() => setArchiveTarget(null)}
        onConfirm={archive}
        title="归档这个助手？"
        message={
          <>
            <strong className="font-semibold text-ink">{botName(archiveTarget, botNames)}</strong>{" "}
            将移入归档，保留会话与记忆。工作空间需保留一个活跃助手。
          </>
        }
        confirmLabel="归档"
        danger
        loading={busy}
      />
    </div>
  );
}
