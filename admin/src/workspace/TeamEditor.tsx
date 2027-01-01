import { tr } from "@/i18n";
import { useRef, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { api, errorMessage } from "@/api";
import { Button, Input, ErrorBanner } from "@/components/ui";
import type { BotTeam } from "@/api-types/BotTeam";
import type { TeamPage } from "@/api-types/TeamPage";
import { BotAvatar } from "./BotAvatar";
import { memberLabeler } from "./teamTimeline";
import { useWorkspace } from "./WorkspaceContext";

type Member = { bot_id: string; role: string; allow_files: boolean };
export function TeamEditor({ token, page, save, cancel }: {
  token: string; page?: TeamPage; save: (result: BotTeam) => void; cancel: () => void;
}) {
  const { bots, loading } = useWorkspace();
  const memberName = memberLabeler(bots.map(b => ({ bot_id: b.id, display_name: b.name })));
  const [name, setName] = useState(page?.team.name ?? "");
  const [coordinator, setCoordinator] = useState(page?.team.coordinator_id ?? "");
  const [files, setFiles] = useState(page?.team.allow_files ?? false);
  const [autoApprove, setAutoApprove] = useState(page?.team.auto_approve_executors ?? false);
  const [members, setMembers] = useState<Member[]>(() =>
    page?.members.filter(m => m.available && m.enabled).map(({ bot_id, role, allow_files }) =>
      ({ bot_id, role, allow_files })) ?? []);
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const form = useRef<HTMLFormElement>(null);
  const [revision] = useState(page?.team.revision);
  const stale = revision !== page?.team.revision;
  const valid = !loading && !stale && name.trim() && members.length &&
    members.some(m => m.bot_id === coordinator) && members.every(m => bots.some(b => b.id === m.bot_id));

  function select(id: string, checked: boolean) {
    if (checked) {
      const prior = page?.members.find(m => m.bot_id === id);
      setMembers([...members, { bot_id: id, role: prior?.role ?? "", allow_files: prior?.allow_files ?? false }]);
      if (!members.some(m => m.bot_id === coordinator)) setCoordinator(id);
    } else {
      const next = members.filter(m => m.bot_id !== id);
      if (id === coordinator) setCoordinator(next[0]?.bot_id ?? "");
      setMembers(next);
    }
  }
  function update(id: string, fields: Partial<Member>) {
    setMembers(members.map(m => m.bot_id === id ? { ...m, ...fields } : m));
  }
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (pending || !valid) return;
    setPending(true);
    setProblem(null);
    try {
      const body = {
        name: name.trim(),
        members,
        coordinator_id: coordinator,
        allow_files: files,
        auto_approve_executors: autoApprove,
      };
      const result = page
        ? await api.put<BotTeam>(`/v1/teams/${page.team.id}`, token, { ...body, revision: page.team.revision })
        : await api.post<BotTeam>("/v1/teams", token, body);
      if (form.current) save(result);
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setPending(false);
    }
  }
  return <form ref={form} className="ws-team-edit" aria-label={tr("群设置")} onSubmit={submit}>
    {page ? <h2>{tr("群设置")}</h2> : <h1>{tr("新建群聊")}</h1>}
    <fieldset disabled={pending}>
      <label>{tr("群名")}<Input required maxLength={64} value={name} placeholder={tr("例如，交付组")}
        onChange={e => setName(e.target.value)} /></label>
      <label className="ws-team-toggle"><input type="checkbox" checked={files}
        onChange={e => setFiles(e.target.checked)} />{tr("允许群助手阅读随消息选择的文件")}</label>
      <label className="ws-team-toggle"><input type="checkbox" checked={autoApprove}
        onChange={e => setAutoApprove(e.target.checked)} />{tr("允许执行者直接 @ 助手回复（免群主批准）")}</label>
      <div className="ws-team-edit-caption"><strong>{tr("群成员 · {0}/8", members.length)}</strong></div>
      {bots.map(bot => {
        const id = bot.id;
        const member = members.find(m => m.bot_id === id);
        const label = memberName(bot.name, id);
        return <div className="ws-team-edit-member" key={id}>
          <label className="ws-team-toggle">
            <input type="checkbox" aria-label={tr("加入 {0}", label)} checked={!!member} disabled={!member && members.length >= 8}
              onChange={e => select(id, e.target.checked)} />
            <BotAvatar bot={bot} size="sm" /><span title={id}>{label}</span>
          </label>
          {member && <>
            <label className="ws-team-toggle"><input type="radio" aria-label={tr("协调者 {0}", label)}
              name="coordinator" checked={id === coordinator} onChange={() => setCoordinator(id)} />{tr("协调者")}</label>
            <Input aria-label={tr("分工 {0}", label)} placeholder={tr("群内分工（可选）")} maxLength={240}
              value={member.role} onChange={e => update(id, { role: e.target.value })} />
            {files && <label className="ws-team-toggle"><input type="checkbox" checked={member.allow_files}
              aria-label={tr("阅读资料 {0}", label)}
              onChange={e => update(id, { allow_files: e.target.checked })} />{tr("阅读资料")}</label>}
          </>}
        </div>;
      })}
      {!bots.length && !loading && <Link to="/bots?new=1">{tr("新建助手")}</Link>}
    </fieldset>
    {problem && <ErrorBanner message={problem} />}
    {stale && <p role="status">{tr("群设置已更新，重新打开可查看最新成员。")}</p>}
    <footer>
      <Button type="button" variant="ghost" disabled={pending} onClick={cancel}>{tr("取消")}</Button>
      <Button type="submit" variant="primary" disabled={!valid} loading={pending}>{page ? tr("保存设置") : tr("创建群聊")}</Button>
    </footer>
  </form>;
}
