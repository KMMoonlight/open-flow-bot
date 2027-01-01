import { tr } from "@/i18n";
import { useState, type FormEvent } from "react";
import { api, ApiError, errorMessage } from "@/api";
import { useAuth } from "@/auth";
import type { BotTeam } from "@/api-types/BotTeam";
import type { TeamPage } from "@/api-types/TeamPage";
import { Button, ConfirmDialog, ErrorBanner, Input, Select } from "@/components/ui";
import { onDesktop, publication, roomKey, sharedRoot, teamBase, type RoomPage } from "./sharedTeams";
import { useWorkspace } from "./WorkspaceContext";
import { memberLabeler } from "./teamTimeline";

type Draft = ReturnType<typeof publication> & { invite: { username: string; role: string } };
function saved<T>(key: string, fallback: T) {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "null") as T | null ?? fallback;
  } catch {
    return fallback;
  }
}

export function PublishTeam({ data, token, user, done }: {
  data: TeamPage; token: string; user: string; done: (team: BotTeam) => void;
}) {
  const key = roomKey("publish", user, data.team.id);
  const [previous] = useState(() => saved<Draft | null>(key, null));
  const [draft] = useState(() => previous ?? publication(data));
  const [username, setUsername] = useState(previous?.invite.username ?? "");
  const [role, setRole] = useState(previous?.invite.role ?? "executor");
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [unknown, setUnknown] = useState(!!previous);
  const [issue, setIssue] = useState<string | null>(null);
  async function submit() {
    if (busy) return;
    setBusy(true);
    setIssue(null);
    const invite = { username: username.trim(), role };
    try {
      localStorage.setItem(key, JSON.stringify({ ...draft, invite }));
      setUnknown(true);
      const team = await api.post<BotTeam>(sharedRoot, token, { ...draft.body, invite });
      if (onDesktop()) await api.post("/v1/local-bindings", token, { room: team.id, mapping: draft.mapping });
      localStorage.setItem(roomKey("mapping", user, team.id), JSON.stringify(draft.mapping));
      localStorage.removeItem(key);
      done(team);
    } catch (error) {
      if (error instanceof ApiError && error.status >= 400 && error.status < 500 && ![401, 408, 429].includes(error.status)) {
        localStorage.removeItem(key);
        setUnknown(false);
      }
      setIssue(errorMessage(error));
    } finally {
      setBusy(false);
      setConfirm(false);
    }
  }
  return <section className="ws-team-people" aria-label={tr("群内同事")}>
    <h2 className="text-section font-semibold">{tr("邀请同事加入共享群")}</h2>
    <p>{tr("将新建共享群「{0}」。原群的消息和文件保留在本机。新成员从接受邀请后开始查看消息。", draft.body.name)}</p>
    <div className="ws-team-people-list">
      {draft.body.members.map(m => <div className="ws-team-person-row" key={m.bot_id}>
        <strong>{m.display_name}</strong>{m.role && <span>{m.role}</span>}
      </div>)}
    </div>
    <p className="text-meta text-ink-muted">{tr("群成员可见助手名称、头像和分工。点名由本机接收，执行者点名需你批准，用量计入你的账号。")}</p>
    <p className="text-meta text-ink-muted">{tr("群文件默认仅成员可读，助手需另行授权。")}</p>
    <form className="ws-team-invite-form" onSubmit={e => {
      e.preventDefault();
      if (unknown) void submit();
      else setConfirm(true);
    }}>
      <Input aria-label={tr("同事账号名")} placeholder={tr("同事账号名")} required maxLength={120} value={username}
        disabled={unknown || busy} onChange={e => setUsername(e.target.value)} />
      <Select aria-label={tr("成员角色")} value={role} disabled={unknown || busy} onChange={e => setRole(e.target.value)}>
        <option value="executor">{tr("执行者")}</option><option value="observer">{tr("观察者")}</option>
      </Select>
      <Button type="submit" variant="primary" disabled={!username.trim() || !draft.body.members.length} loading={busy}>
        {unknown ? tr("核对邀请") : tr("邀请成员")}
      </Button>
    </form>
    {unknown && !busy && <p role="status">{tr("邀请结果待核对。重试会沿用本次建群请求。")}</p>}
    {issue && <ErrorBanner message={issue} />}
    <ConfirmDialog open={confirm} title={tr("邀请「{0}」？", username.trim())}
      message={tr("新建共享群「") + draft.body.name + tr("」，对方将以") + (role === "observer" ? tr("观察者身份阅读加入后的消息。") : tr("执行者身份发消息、共享文件和点名助手。"))}
      confirmLabel={tr("建群并邀请")} loading={busy} onClose={() => setConfirm(false)} onConfirm={() => void submit()} />
  </section>;
}

export function SharedTeamEditor({ data, token, close, update }: {
  data: RoomPage; token: string; close: () => void; update: (snapshot: RoomPage) => void;
}) {
  const { me } = useAuth();
  const { bots } = useWorkspace();
  const key = roomKey("mapping", me!.user.id, data.team.id);
  const [mapping, setMapping] = useState(() => saved<Record<string, string>>(key, {}));
  const [members, setMembers] = useState(() => data.members.map(({ bot_id, display_name, avatar, role, allow_files }) =>
    ({ bot_id, display_name, avatar, role, allow_files })));
  const [name, setName] = useState(data.team.name);
  const [files, setFiles] = useState(data.team.allow_files);
  const [auto, setAuto] = useState(data.team.auto_approve_executors);
  const [revision] = useState(data.team.revision);
  const [error, setError] = useState<string | null>(null);
  const [bind, setBind] = useState<{ bot_id: string; remove: boolean; name: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const stale = data.team.revision !== revision;
  const identityChanged = members.some(m => {
    const original = data.members.find(item => item.bot_id === m.bot_id);
    return original?.display_name !== m.display_name || original?.role !== m.role;
  });
  const label = memberLabeler(bots.map(b => ({ bot_id: b.id, display_name: b.name })));
  async function save(e: FormEvent) {
    e.preventDefault();
    if (busy || stale) return;
    setBusy(true);
    setError(null);
    try {
      const team = await api.put<BotTeam>(teamBase(data.team.id), token, {
        name, members, revision, coordinator_id: data.team.coordinator_id,
        allow_files: files, auto_approve_executors: auto,
      });
      update({ ...data, team, members: data.members.map(m => ({ ...m, ...members.find(other => m.bot_id === other.bot_id) })) });
      close();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  async function rebind() {
    if (busy || stale || !bind) return;
    setBusy(true);
    setError(null);
    try {
      const current = saved<Record<string, string>>(key, {});
      if (bind.remove) delete current[bind.bot_id];
      else current[bind.bot_id] = mapping[bind.bot_id];
      const team = await api.post<BotTeam>(teamBase(data.team.id) + "/bindings", token, {
        bot_id: bind.bot_id, revision, device_id: bind.remove ? "" : undefined,
      });
      if (onDesktop()) await api.post("/v1/local-bindings", token, { room: data.team.id, mapping: { [bind.bot_id]: bind.remove ? null : current[bind.bot_id] } });
      localStorage.setItem(key, JSON.stringify(current));
      update({ ...data, team, bindings: { ...data.bindings, [bind.bot_id]: bind.remove ? null : me!.device_id } });
      close();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
      setBind(null);
    }
  }
  return <form className="ws-team-edit" aria-label={tr("共享群设置")} onSubmit={save}>
    <h2>{tr("共享群设置")}</h2>
    <fieldset disabled={busy || stale}>
      <label>{tr("群名")}<Input required value={name} maxLength={64} onChange={e => setName(e.target.value)} /></label>
      <label className="ws-team-toggle"><input type="checkbox" checked={files} onChange={e => setFiles(e.target.checked)} />{tr("允许指定助手阅读随消息选择的文件")}</label>
      <label className="ws-team-toggle"><input type="checkbox" checked={auto} onChange={e => setAuto(e.target.checked)} />{tr("允许执行者直接点名助手，模型用量计入我的账号")}</label>
      <div className="ws-team-edit-caption">
        <strong>{tr("群助手")}</strong>
        {(identityChanged || (auto && !data.team.auto_approve_executors)) && <span>{tr("使用公开名称、分工和本次消息回复")}</span>}
      </div>
      {members.map(m => {
        const target = data.bindings?.[m.bot_id];
        const here = target === me?.device_id && !!target;
        const local = bots.some(b => b.id === mapping[m.bot_id]) ? mapping[m.bot_id] : "";
        const edit = (patch: Partial<typeof m>) => setMembers(members.map(item => item.bot_id === m.bot_id ? { ...item, ...patch } : item));
        return <div className="ws-team-edit-member" key={m.bot_id}>
          <label>{tr("公开名称")}<Input required value={m.display_name} maxLength={80} onChange={e => edit({ display_name: e.target.value })} /></label>
          <span className="text-meta">{here ? tr("已绑定本机") : target ? tr("已绑定其他设备") : tr("等待绑定设备")}</span>
          <label>{tr("公开分工")}<Input value={m.role} maxLength={240} onChange={e => edit({ role: e.target.value })} /></label>
          <div>{files && <label className="ws-team-toggle"><input type="checkbox" checked={m.allow_files} onChange={e => edit({ allow_files: e.target.checked })} />{tr("阅读资料")}</label>}</div>
          {onDesktop() && <>
            <label>{tr("本机助手")}<Select aria-label={tr("本机助手 ") + label(m.display_name, m.bot_id)} value={local} onChange={e => setMapping({ ...mapping, [m.bot_id]: e.target.value })}>
              <option value="">{tr("选择本机助手")}</option>
              {bots.map(b => <option key={b.id} value={b.id}>{label(b.name, b.id)}</option>)}
            </Select></label>
            <div className="flex flex-wrap gap-2">
              <Button type="button" size="sm" disabled={!local} onClick={() => setBind({ ...m, name: m.display_name, remove: false })}>{tr("绑定本机")}</Button>
              {target && <Button type="button" size="sm" variant="ghost" onClick={() => setBind({ ...m, name: m.display_name, remove: true })}>{tr("解除绑定")}</Button>}
            </div>
          </>}
        </div>;
      })}
    </fieldset>
    {stale && <p role="status">{tr("群设置已更新，请重新打开后核对。")}</p>}
    {error && <ErrorBanner message={error} />}
    <footer><Button type="button" variant="ghost" disabled={busy} onClick={close}>{tr("取消")}</Button>
      <Button type="submit" variant="primary" disabled={stale || !name.trim()} loading={busy}>{tr("保存设置")}</Button></footer>
    <ConfirmDialog open={!!bind} title={bind?.remove ? tr("解除绑定「{0}」？", bind.name) : tr("绑定本机「{0}」？", bind?.name)}
      message={bind?.remove ? tr("操作后停止在原设备领取新指派。") : tr("新指派由本机接收。原设备会停止领取，已发布的分工继续生效。")}
      loading={busy} confirmLabel={bind?.remove ? tr("解除绑定") : tr("绑定本机")} onClose={() => setBind(null)} onConfirm={() => void rebind()} />
  </form>;
}
