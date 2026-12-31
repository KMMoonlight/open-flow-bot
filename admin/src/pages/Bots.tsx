import { animateList } from "@/components/listMotion";
import { useBotNames } from "@/workspace/useBotNames";
import { EmptyIllustration } from "@/components/EmptyIllustration";
import { useMemo, useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router-dom";
import type {ModelMenu} from "@/api-types/ModelMenu";
import { modelTitle } from "@/reasoning";
import { BotAvatar, AvatarPicker, botName } from "@/workspace/BotAvatar";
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
  avatar: string;
  description: string;
  model: string;
  provider:string;
  system_prompt: string;
}

const emptyForm: FormState = {
  name: "",
  avatar: "",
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

export function BotsPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const [query, setQuery] = useState("");
  const [showArchived, setShowArchived] = useState(false);
  const [params, setParams] = useSearchParams();
  const creating = params.get("new") === "1";
  const editId = params.get("edit");
  const [busy, setBusy] = useState(false);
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

  const hasArchived = (bots.data ?? []).some((bot) => Boolean(bot.archived_at));

  const editing = bots.data?.find(bot => bot.id === editId) ?? null;
  const openCreate = () => setParams({ new: "1" });
  const openEdit = (bot: Bot) => setParams({ edit: bot.id });
  const closeEditor = () => setParams({}, { replace: true });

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
        <div ref={animateList} className="ws-bot-cards">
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
                <Button variant="ghost" size="sm" onClick={() => openEdit(bot)}>更换头像</Button>
                <Link to={`/?bot=${bot.id}`} className="ws-bot-card-chat">
                  <span>开始对话</span>
                  <ArrowUpRight size={16} strokeWidth={1.5} />
                </Link>
              </div>
            )}
          </article>)}
        </div>
      )}

      {(creating || editing) && (
        <BotEditor
          key={editing?.id ?? "new"}
          editing={editing}
          title={editing ? `编辑助手 · ${botName(editing, botNames)}` : "新建助手"}
          close={closeEditor}
        />
      )}
      {editId && !editing && !bots.loading && !bots.error && <ErrorBanner message="找不到这个助手，请从列表重新选择。" />}

      <ConfirmDialog
        open={Boolean(archiveTarget)}
        onClose={() => setArchiveTarget(null)}
        onConfirm={archive}
        title="归档这个助手？"
        message={
          <>
            <strong className="font-semibold text-ink">{botName(archiveTarget, botNames)}</strong>{" "}
            将移入归档，保留会话与记忆。
          </>
        }
        confirmLabel="归档"
        danger
        loading={busy}
      />
    </div>
  );
}

function BotEditor({ editing, title, close }: {
  editing: Bot | null;
  title: string;
  close: () => void;
}) {
  const token = useAuth().token!;
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [form, setForm] = useState<FormState>(() => editing ? {
    name: editing.name,
    avatar: editing.avatar ?? "",
    description: editing.description,
    model: currentModel(editing),
    provider: provider(editing),
    system_prompt: editing.system_prompt,
  } : emptyForm);
  const menu=useAsync(signal=>
    api.get<ModelMenu>("/v1/model-choices",token,{bot_id:editing?.id},signal), [token, editing?.id]);
  const modelChanged=!!editing&&(form.model!==currentModel(editing)||form.provider!==provider(editing));
  const matches=menu.data?.options.find(c=>c.model===form.model&&c.provider===(form.provider||menu.data?.follow?.provider));
  const custom=form.provider==="#manual";

  async function save(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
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
      ...(form.avatar !== (editing?.avatar ?? "") ? { avatar: form.avatar } : {}),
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
      close();
      invalidate("bots");
    } catch (caught) {
      setFormError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      open
      onClose={() => { if (!busy) close(); }}
      title={title}
      footer={
        <>
          {formError && (
            <div className="max-h-24 min-w-0 flex-1 overflow-y-auto">
              <ErrorBanner message={formError} />
            </div>
          )}
          <Button
            variant="ghost"
            onClick={close}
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
      <form onSubmit={save} className="space-y-3 max-sm:-mx-1 [@media(max-height:840px)]:space-y-2">
        <Field label="名称">
          <Input
            value={form.name}
            onChange={(event) => setForm({ ...form, name: event.target.value })}
            placeholder="输入助手名称"
            maxLength={80}
            data-autofocus
            required
          />
        </Field>
        <AvatarPicker
          kind="bot"
          bot={editing ? { id: editing.id, name: editing.name } : undefined}
          value={form.avatar}
          onChange={avatar => setForm({ ...form, avatar })}
        />
        <Field label="描述">
          <Input
            value={form.description}
            onChange={(event) =>
              setForm({ ...form, description: event.target.value })
            }
            placeholder="简述助手的用途"
          />
        </Field>
        <Field label="助手默认模型">
          <Select aria-label="助手默认模型" value={custom?"#manual":matches?matches.provider+"/"+matches.model:form.model||form.provider?"current":""}
            onChange={e=>{
              const option=menu.data?.options.find(c=>c.provider+"/"+c.model===e.target.value);
              if(e.target.value==="current")return;
              setForm({...form,model:option?.model??"",provider:option?.provider??e.target.value});
            }}>
            <option value="">跟随账号偏好</option>
            {!matches&&!custom&&(form.model||form.provider)&&<option value="current">{form.provider?form.provider+" / ":""}{form.model||"服务默认模型"}</option>}
            {menu.data?.options.map(c=><option key={c.provider+"/"+c.model} value={c.provider+"/"+c.model}>{modelTitle(c.model, c.name, c.provider)}</option>)}
            {(menu.data?.allow_manual || custom) && <option value="#manual">手动指定模型</option>}
          </Select>
        </Field>
        {custom&&<Input aria-label="自定义模型" value={form.model} onChange={e=>setForm({...form,model:e.target.value})} placeholder="填写账号服务中的模型名称" maxLength={200}/>}
        {menu.error&&<ErrorBanner message={menu.error} onRetry={menu.reload}/>}
        <Field label="系统提示词">
          <Textarea
            value={form.system_prompt}
            onChange={(event) =>
              setForm({ ...form, system_prompt: event.target.value })
            }
            placeholder="说明助手的职责和工作方式"
            className="min-h-32 [@media(max-height:840px)]:min-h-16"
          />
        </Field>
      </form>
    </Modal>
  );
}
