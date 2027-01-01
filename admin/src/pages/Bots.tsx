import { tr } from "@/i18n";
import { animateList } from "@/components/listMotion";
import { useBotNames } from "@/workspace/useBotNames";
import { EmptyIllustration } from "@/components/EmptyIllustration";
import { useMemo, useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router-dom";
import type { ModelMenu } from "@/api-types/ModelMenu";
import { modelTitle } from "@/reasoning";
import { BotAvatar, AvatarPicker, botName } from "@/workspace/BotAvatar";
import { useProgressRefresh } from "@/workspace/useProgressRefresh";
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
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  Field,
  IconButton,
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

function currentModel(bot: Bot) {
  return typeof bot.settings.model === "string" ? bot.settings.model : bot.model ?? "";
}

function provider(bot: Bot) {
  return typeof bot.settings.model_provider === "string" ? bot.settings.model_provider : "";
}

async function loadModelMenus(bots: Bot[], token: string, signal: AbortSignal) {
  const active = bots.filter(bot => !bot.archived_at);
  const base = active.find(bot => !provider(bot)) ?? active[0];
  const sources = new Map<string, string>();
  if (base) sources.set(provider(base), base.id);
  for (const bot of active) {
    if (!currentModel(bot)) sources.set(provider(bot), bot.id);
  }
  const menus = await Promise.all(Array.from(sources, async ([service, id]) => {
    const menu = await api.get<ModelMenu>("/v1/model-choices", token, { bot_id: id }, signal);
    return { service, menu };
  }));
  return {
    defaults: new Map(menus.map(({ service, menu }) => [service, menu.follow])),
    options: menus[0]?.menu.options ?? [],
  };
}

function modelDisplay(bot: Bot, menus: Awaited<ReturnType<typeof loadModelMenus>> | null) {
  const service = provider(bot);
  const follow = menus?.defaults.get(service);
  const id = currentModel(bot) || follow?.model || "";
  const source = service || follow?.provider;
  const option = menus?.options.find(item => item.provider === source && item.model === id);
  const name = option?.name?.trim() || id;
  return { name, title: id ? modelTitle(id, name, source) : "" };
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
  useDocumentTitle(tr("助手"));

  const bots = useAsync(
    (signal) => api.get<Bot[]>("/v1/bots", token, { include_archived: "true" }, signal),
    [token], "bots",
  );
  useProgressRefresh(bots.reload, bots.loading, 0);
  const menus = useAsync(
    signal => loadModelMenus(bots.data ?? [], token, signal),
    [token, bots.data],
  );
  const modelStatus = menus.loading ? tr("加载中…") : menus.error ? tr("模型加载失败") : tr("默认模型待连接");

  const listed = useMemo(
    () => (bots.data ?? []).filter(bot => showArchived || !bot.archived_at),
    [bots.data, showArchived],
  );
  const botNames = useBotNames(listed);
  const visible = useMemo(() => {
    const term = query.trim().toLowerCase();
    return listed.map(bot => ({
      bot,
      name: botName(bot, botNames),
      model: modelDisplay(bot, menus.data),
    })).filter(({ bot, name, model }) =>
      !term || name.toLowerCase().includes(term) ||
      bot.description.toLowerCase().includes(term) ||
      model.title.toLowerCase().includes(term)
    );
  }, [listed, botNames, menus.data, query]);

  const editing = bots.data?.find(bot => bot.id === editId) ?? null;
  const openCreate = () => setParams({ new: "1" });
  const openEdit = (bot: Bot) => setParams({ edit: bot.id });
  const closeEditor = () => setParams({}, { replace: true });

  async function archive() {
    if (!archiveTarget) return;
    setBusy(true);
    try {
      await api.delete(`/v1/bots/${archiveTarget.id}`, token);
      toast.push(tr("助手已归档"));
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
      toast.push(tr("助手已恢复"));
      invalidate("bots");
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title={tr("助手")}
        actions={
          <Button variant="primary" icon={Plus} onClick={openCreate}>
            {tr("新建助手")}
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
            aria-label={tr("搜索助手")}
            placeholder={tr("搜索助手")}
            className="pl-8"
          />
        </div>
        {(showArchived || bots.data?.some(bot => bot.archived_at)) && (
          <label className="flex cursor-pointer items-center gap-2 px-2 py-1 text-action text-ink-muted">
            <input
              type="checkbox"
              checked={showArchived}
              onChange={(event) => setShowArchived(event.target.checked)}
              className="accent-[var(--color-primary)]"
            />
            {tr("显示已归档")}
          </label>
        )}
      </div>

      {menus.error && !bots.error && <ErrorBanner message={menus.error} onRetry={menus.reload} />}
      {bots.error ? (
        <ErrorBanner message={bots.error} onRetry={bots.reload} />
      ) : bots.loading && !bots.data ? (
        <LoadingRows rows={5} columns={3} />
      ) : !bots.data?.length ? (
        <div className="flex flex-col items-center px-6 py-10">
          <EmptyIllustration kind="chat" />
          <div className="text-body font-semibold text-ink">{tr("创建第一个助手")}</div>
          <Button className="mt-4" variant="primary" icon={Plus} onClick={openCreate}>
            {tr("新建助手")}
          </Button>
        </div>
      ) : visible.length === 0 ? (
        <EmptyState icon={BotIcon} title={listed.length ? tr("换个关键词查找助手") : tr("勾选「显示已归档」查看并恢复助手")} />
      ) : (
        <ul ref={animateList} aria-label={tr("助手列表")} className="divide-y divide-hairline">
          {visible.map(({ bot, name, model }) => {
            const label = bot.archived_at ? tr("已归档") : model.name || modelStatus;
            const description = bot.description.trim();
            return (
              <li className="ws-assistant-row" key={bot.id}>
                <BotAvatar bot={bot} />
                <div className="min-w-0 flex-1">
                  <h2 className="truncate text-[15px] font-semibold text-ink" title={name}>{name}</h2>
                  <p className="flex items-center gap-2 text-action text-ink-muted">
                    <span className="max-w-1/2 shrink-0 truncate only:max-w-full" title={bot.archived_at ? undefined : model.title}>{label}</span>
                    {description && (
                      <span className="truncate border-l border-hairline-strong pl-2" title={description}>{description}</span>
                    )}
                  </p>
                </div>
                <div className="flex shrink-0 items-center gap-1">
                  {!bot.archived_at && (
                    <Button variant="ghost" size="sm" onClick={() => openEdit(bot)} aria-label={tr("更换头像 · {0}", name)}>{tr("更换头像")}</Button>
                  )}
                  <IconButton icon={Pencil} label={tr("编辑 {0}", name)} onClick={() => openEdit(bot)} />
                  {bot.archived_at ? (
                    <IconButton icon={ArchiveRestore} label={tr("恢复 {0}", name)} onClick={() => restore(bot)} />
                  ) : (
                    <>
                      <IconButton icon={Archive} label={tr("归档 {0}", name)} onClick={() => setArchiveTarget(bot)} />
                      <Link to={`/?bot=${bot.id}`} className="btn btn-secondary btn-sm ml-2" aria-label={tr("与「{0}」开始对话", name)}>
                        {tr("开始对话")}
                        <ArrowUpRight size={16} strokeWidth={1.5} />
                      </Link>
                    </>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}

      {(creating || editing) && (
        <BotEditor
          key={editing?.id ?? "new"}
          editing={editing}
          title={editing ? tr("编辑助手 · {0}", botName(editing, botNames)) : tr("新建助手")}
          close={closeEditor}
        />
      )}
      {editId && !editing && !bots.loading && !bots.error && <ErrorBanner message={tr("找不到这个助手，请从列表重新选择。")} />}

      <ConfirmDialog
        open={Boolean(archiveTarget)}
        onClose={() => setArchiveTarget(null)}
        onConfirm={archive}
        title={tr("归档这个助手？")}
        message={
          <>
            <strong className="font-semibold text-ink">{botName(archiveTarget, botNames)}</strong>{" "}
            {tr("将移入归档，保留会话与记忆。")}
          </>
        }
        confirmLabel={tr("归档")}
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
      setFormError(tr("请输入名称"));
      return;
    }
    const model = form.model.trim();
    if(custom&&!model){
      setFormError(tr("填写模型名称，或选择跟随账号偏好"));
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
        toast.push(tr("助手已更新"));
      } else {
        await api.post<Bot>("/v1/bots", token, payload);
        toast.push(tr("助手已创建"));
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
            {tr("取消")}
          </Button>
          <Button variant="primary" onClick={save} loading={busy} type="submit">
            {editing ? tr("保存更改") : tr("创建助手")}
          </Button>
        </>
      }
    >
      <form onSubmit={save} className="space-y-3 max-sm:-mx-1 [@media(max-height:840px)]:space-y-2">
        <Field label={tr("名称")}>
          <Input
            value={form.name}
            onChange={(event) => setForm({ ...form, name: event.target.value })}
            placeholder={tr("输入助手名称")}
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
        <Field label={tr("描述")}>
          <Input
            value={form.description}
            onChange={(event) =>
              setForm({ ...form, description: event.target.value })
            }
            placeholder={tr("简述助手的用途")}
          />
        </Field>
        <Field label={tr("助手默认模型")}>
          <Select aria-label={tr("助手默认模型")} value={custom?"#manual":matches?matches.provider+"/"+matches.model:form.model||form.provider?"current":""}
            onChange={e=>{
              const option=menu.data?.options.find(c=>c.provider+"/"+c.model===e.target.value);
              if(e.target.value==="current")return;
              setForm({...form,model:option?.model??"",provider:option?.provider??e.target.value});
            }}>
            <option value="">{tr("跟随账号偏好")}</option>
            {!matches&&!custom&&(form.model||form.provider)&&<option value="current">{form.provider?form.provider+" / ":""}{form.model||tr("服务默认模型")}</option>}
            {menu.data?.options.map(c=><option key={c.provider+"/"+c.model} value={c.provider+"/"+c.model}>{modelTitle(c.model, c.name, c.provider)}</option>)}
            {(menu.data?.allow_manual || custom) && <option value="#manual">{tr("手动指定模型")}</option>}
          </Select>
        </Field>
        {custom&&<Input aria-label={tr("自定义模型")} value={form.model} onChange={e=>setForm({...form,model:e.target.value})} placeholder={tr("填写账号服务中的模型名称")} maxLength={200}/>}
        {menu.error&&<ErrorBanner message={menu.error} onRetry={menu.reload}/>}
        <Field label={tr("系统提示词")}>
          <Textarea
            value={form.system_prompt}
            onChange={(event) =>
              setForm({ ...form, system_prompt: event.target.value })
            }
            placeholder={tr("说明助手的职责和工作方式")}
            className="min-h-32 [@media(max-height:840px)]:min-h-16"
          />
        </Field>
      </form>
    </Modal>
  );
}
