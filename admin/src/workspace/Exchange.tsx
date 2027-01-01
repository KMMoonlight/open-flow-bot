import { localizedLabels, tr } from "@/i18n";
import { useEffect, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { useAuth } from "@/auth";
import { useAsync } from "@/hooks";
import { api, downloadFile } from "@/api";
import { Button, ErrorBanner, Input, Select, Textarea } from "@/components/ui";
import type { ProjectSummary } from "@/api-types/ProjectSummary";
import type { ProjectRoom } from "@/api-types/ProjectRoom";
import type { SharePreview } from "@/api-types/SharePreview";
import type { ExchangeNotice } from "@/api-types/ExchangeNotice";
import type { Exchange as Thread } from "@/api-types/Exchange";
import type { ExchangeChange } from "@/api-types/ExchangeChange";
import { useAction } from "./useAction";
import "./exchange.css";

const purpose: Record<string, string> = localizedLabels({ review: "请同事复核", handoff: "交给同事继续" });
const scope: Record<string, string> = localizedLabels({
  review: "逐段反馈、请求修改、确认这版",
  handoff: "接手、编辑并回交新版",
});
const stage: Record<string, string> = localizedLabels({
  shared: "已分享",
  review: "等复核",
  changes: "等修改",
  approved: "已通过",
  offered: "等接手",
  taken: "已接手",
  returned: "已回交",
});
const base = "/v1/projects";
const link = (p: string, e: string) => "/projects/" + p + "?exchange=" + e;
function ShareForm({ room, origin }: { room: ProjectRoom; origin: string }) {
  const { token } = useAuth();
  const [kind, set] = useState("review");
  const [target, pick] = useState("");
  const [goal, edit] = useState("");
  const [issues, explain] = useState("");
  const [ref, reference] = useState("");
  const { error, busy, run } = useAction();
  const [preview, show] = useState<SharePreview>();
  const [sent, finish] = useState<ExchangeNotice>();
  const path = base + "/" + room.info.id + "/exchanges";
  const members = room.members.filter(
    (m) => m.status === "active" && m.id !== room.info.membership && m.role !== "observer"
  );
  const options = room.items.filter((i) => ["file", "excerpt", "result"].includes(i.kind) && i.state === "published");
  const recipient = members.find((m) => m.id === target);
  const body = {
    membership: room.info.membership,
    origin,
    kind,
    goal,
    issues,
    related: ref || null,
    recipient: recipient?.id,
  };
  if (sent)
    return (
      <div className="up-row">
        <span role="status">
          {tr("已分享给 ")}{preview?.recipient} · {stage[sent.state]}
        </span>
        <Link className="up-link" to={link(room.info.id, sent.id)}>
          {tr("查看进度")}
        </Link>
      </div>
    );
  if (preview)
    return (
      <div className="up-stack">
        <strong>
          {purpose[kind]} · {preview.recipient}（
          {preview.role === "owner" ? tr("项目负责人") : preview.role === "observer" ? tr("观察者") : tr("执行者")}）
        </strong>
        <span>
          {tr("{0} · {1} · 固定快照", scope[kind], preview.changes)}
        </span>
        <span>{preview.goal}</span>
        {preview.issues && <span>{tr("待解决 · {0}", preview.issues)}</span>}
        <pre className="up-body">{preview.body}</pre>
        {preview.reference_text && (
          <>
            <strong>{tr("获准引用 · {0}", preview.reference_name)}</strong>
            <pre className="up-body">{preview.reference_text}</pre>
          </>
        )}
        <div className="up-row">
          <Button
            type="button"
            loading={busy}
            onClick={() =>
              run(async () => finish(await api.post<ExchangeNotice>(path, token!, { ...body, digest: preview.digest })))
            }
          >
            {tr("确认分享")}
          </Button>
          <button type="button" disabled={busy} onClick={() => show(undefined)}>
            {tr("调整范围")}
          </button>
        </div>
        {error && <ErrorBanner message={error} />}
      </div>
    );
  return (
    <div className="up-stack">
      <label className="up-field">
        {tr("希望对方做什么")}
        <Select
          value={kind}
          disabled={busy}
          onChange={(e) => {
            set(e.target.value);
            pick("");
          }}
        >
          {Object.entries(purpose).map(([k, v]) => (
            <option value={k} key={k}>
              {v}
            </option>
          ))}
        </Select>
      </label>
      {members.length ? (
        <>
          <label className="up-field">
            {tr("接收人")}
            <Select value={target} onChange={(e) => pick(e.target.value)} disabled={busy}>
              <option value="">{tr("选择项目成员")}</option>
              {members.map((m) => (
                <option value={m.id} key={m.id}>
                  {m.name}
                </option>
              ))}
            </Select>
          </label>
          <label className="up-field">
            {tr("目标")}
            <Input
              value={goal}
              disabled={busy}
              maxLength={500}
              onChange={(e) => edit(e.target.value)}
              placeholder={tr("下一步要完成什么")}
            />
          </label>
          <label className="up-field">
            {tr("待解决的问题")}
            <Textarea rows={2} maxLength={2000} value={issues} disabled={busy} onChange={(e) => explain(e.target.value)} />
          </label>
          {!!options.length && (
            <label className="up-field">
              {tr("引用项目资料")}
              <Select disabled={busy} value={ref} onChange={(e) => reference(e.target.value)}>
                <option value="">{tr("仅这版正文")}</option>
                {options.map((i) => (
                  <option key={i.id} value={i.id}>
                    {i.title} · {i.text.slice(0, 30)}
                  </option>
                ))}
              </Select>
            </label>
          )}
          <div className="up-row">
            <Button
              type="button"
              disabled={!recipient || !goal.trim()}
              loading={busy}
              onClick={() => run(async () => show(await api.post<SharePreview>(path + "/preview", token!, body)))}
            >
              {tr("预览分享")}
            </Button>
          </div>
        </>
      ) : (
        <Link className="up-link" to={"/projects/" + room.info.id}>
          {tr("邀请同事以执行者身份加入项目")}
        </Link>
      )}
      {error && <ErrorBanner message={error} />}
    </div>
  );
}
export function ShareResult({ origin }: { origin: string }) {
  const { token } = useAuth();
  const list = useAsync((signal) => api.get<ProjectSummary[]>(base, token!, undefined, signal), [token]);
  const options = list.data?.filter((p) => p.status === "active" && p.role !== "observer") ?? [];
  const [selected, set] = useState("");
  const id = selected || options[0]?.id;
  const room = useAsync(
    (signal) => (id ? api.get<ProjectRoom>(base + "/" + id, token!, undefined, signal) : Promise.resolve(null)),
    [id, token]
  );
  return (
    <section className="up-stack ws-exchange" aria-label={tr("分享与交接")}>
      {options.length ? (
        <label className="up-field">
          {tr("所在项目")}
          <Select value={id} onChange={(e) => set(e.target.value)}>
            {options.map((x) => (
              <option key={x.id} value={x.id}>
                {x.title} · {x.owner_name}
              </option>
            ))}
          </Select>
        </label>
      ) : (
        list.data && (
          <Link className="up-link" to="/projects">
            {tr("创建协作项目并邀请同事")}
          </Link>
        )
      )}
      {room.data && <ShareForm key={id} room={room.data} origin={origin} />}
      {(list.loading || room.loading) && <span role="status">{tr("正在读取成员…")}</span>}
      {(room.error || list.error) && (
        <ErrorBanner
          message={room.error || list.error!}
          onRetry={() => {
            list.reload();
            room.reload();
          }}
        />
      )}
    </section>
  );
}

type Props = { room: ProjectRoom; reload: () => void };
function Detail({ room, data, reload, refreshing }: { data: Thread; refreshing: boolean } & Props) {
  const { token } = useAuth();
  const { info: i, editions, comments } = data;
  const path = base + "/" + room.info.id + "/exchanges/" + i.id;
  const { busy: acting, error, run } = useAction(reload);
  const busy = acting || refreshing;
  const [number, pick] = useState(i.edition);
  const [line, focus] = useState(0);
  const [text, setText] = useState("");
  const [editing, set] = useState(false);
  const [next, edit] = useState(editions[0].body);
  const [changes, note] = useState("");
  const [confirm, verify] = useState(false);
  const mine = room.info.membership;
  const sender = i.sender === mine;
  const current = editions.find((e) => e.edition === number)!;
  const latest = number === i.edition;
  const writer = latest && ((sender && i.kind === "review") || (!sender && i.state === "taken"));
  const feedback = latest && i.kind === "review" && ["review", "changes"].includes(i.state);
  const open = comments.filter((c) => !c.resolved);
  const name = (member: string) => room.members.find((m) => m.id === member)?.name;
  const act = (action: string, fields: Partial<ExchangeChange> = {}) =>
    run(async () => {
      await api.post(path, token!, { action, membership: mine, revision: i.revision, edition: i.edition, ...fields });
      if (action === "comment") {
        focus(0);
        setText("");
      }
      if (action === "revoke") verify(false);
    });
  return (
    <div className="up-stack">
      <span>{tr("目标 · {0}", data.goal)}</span>
      {data.issues && <span>{tr("待解决 · {0}", data.issues)}</span>}
      {data.reference_text && (
        <details>
          <summary>{tr("引用 · {0}", data.reference_name)}</summary>
          <pre className="up-body">{data.reference_text}</pre>
        </details>
      )}
      <div className="up-row">
        <Select
          aria-label={tr("查看分享版本")}
          value={number}
          onChange={(e) => {
            pick(+e.target.value);
            focus(0);
            set(false);
          }}
        >
          {editions.map((e) => (
            <option key={e.edition} value={e.edition}>
              {tr("第 {0} 版 · ", e.edition)}{name(e.author)}
            </option>
          ))}
        </Select>
        <button
          className="up-link"
          disabled={busy}
          onClick={() => run(() => downloadFile(path + "/versions/" + number, token!, tr("成果-第") + number + tr("版.txt")))}
        >
          {tr("下载这版")}
        </button>
      </div>
      <small>
        {current.edition > 1 && tr("本次变更 · ")}
        {current.changes}
      </small>
      {feedback ? (
        <div className="ws-comment-lines" aria-label={tr("选择反馈段落")}>
          {current.body.split(/\r?\n/).map((s, n) =>
            s.trim() ? (
              <button
                type="button"
                key={n}
                aria-label={tr("反馈第 {0} 行", n + 1)}
                aria-pressed={n + 1 === line}
                onClick={() => focus(n + 1)}
              >
                <small>{n + 1}</small>
                <span>{s}</span>
              </button>
            ) : (
              <br key={n} />
            )
          )}
        </div>
      ) : (
        <pre className="up-body">{current.body}</pre>
      )}
      {feedback && line > 0 && (
        <div className="up-stack">
          <label className="up-field">
            {tr("第 {0} 行的意见", line)}
            <Textarea rows={2} value={text} readOnly={acting} maxLength={2000} onChange={(e) => setText(e.target.value)} />
          </label>
          <div className="up-row">
            <Button disabled={busy || !text.trim()} onClick={() => act("comment", { line, text })}>
              {tr("提交意见")}
            </Button>
            <button onClick={() => focus(0)}>{tr("收起")}</button>
          </div>
        </div>
      )}
      {comments.map((c) => (
        <div key={c.id} className="ws-exchange-note up-stack">
          <small>
            {tr("第 {0} 版 · 第 {1} 行 · ", c.edition, c.line)}{name(c.author)} · {c.resolved ? tr("已解决") : tr("待解决")}
          </small>
          <blockquote>{c.anchor}</blockquote>
          <div>{c.body}</div>
          {!c.resolved && feedback && (
            <button className="up-link" disabled={busy} onClick={() => act("resolve", { comment: c.id })}>
              {tr("标为已解决")}
            </button>
          )}
        </div>
      ))}
      {!sender && i.state === "review" && latest && (
        <div className="up-row">
          <Button disabled={busy || !!open.length} onClick={() => act("approve")}>
            {tr("通过第 {0} 版", number)}
          </Button>
          {!!open.length && (
            <Button disabled={busy} onClick={() => act("request")}>
              {tr("请对方修改")}
            </Button>
          )}
        </div>
      )}
      {!sender && i.state === "offered" && (
        <div className="up-row">
          <span>{tr("接手人 · ")}{name(mine)}{tr(" · 使用你的项目编辑权限，人工处理费用为零")}</span>
          <Button disabled={busy} onClick={() => act("take")}>
            {tr("接手这项工作")}
          </Button>
        </div>
      )}
      {writer &&
        (editing ? (
          <div className="up-stack">
            <label className="up-field">
              {tr("新版正文")}
              <Textarea rows={6} maxLength={65536} value={next} onChange={(e) => edit(e.target.value)} />
            </label>
            <label className="up-field">
              {tr("本次改动与待核对项")}
              <Textarea rows={2} maxLength={1000} value={changes} onChange={(e) => note(e.target.value)} />
            </label>
            <div className="up-row">
              <Button
                loading={busy}
                disabled={!changes.trim() || !next.trim() || next === current.body}
                onClick={() => act(sender ? "revise" : "return", { text: next, changes })}
              >
                {sender ? tr("提交新版复核") : tr("回交给") + name(i.sender)}
              </Button>
              <button disabled={busy} onClick={() => set(false)}>
                {tr("取消")}
              </button>
            </div>
          </div>
        ) : (
          <button className="up-link" onClick={() => set(true)}>
            {sender ? tr("更新这一版") : tr("继续编辑")}
          </button>
        ))}
      {sender &&
        (confirm ? (
          <div className="up-row">
            <span>{tr("将关闭你和 ")}{name(i.recipient)}{tr(" 的这份分享及所有版本的访问。")}</span>
            <Button disabled={busy} onClick={() => act("revoke")}>
              {tr("确认收回")}
            </Button>
            <button onClick={() => verify(false)}>{tr("取消")}</button>
          </div>
        ) : (
          <button className="up-link" onClick={() => verify(true)}>
            {tr("收回分享")}
          </button>
        ))}
      {error && <ErrorBanner message={error} onRetry={reload} />}
    </div>
  );
}

function Open({ room, reload, notice }: { notice: ExchangeNotice } & Props) {
  const { token } = useAuth();
  const path = base + "/" + room.info.id + "/exchanges/" + notice.id;
  const {
    data,
    loading,
    error,
    reload: refresh,
  } = useAsync((signal) => api.get<Thread>(path, token!, undefined, signal), [path, token, notice.edition]);
  const stale = !!data && data.info.revision < notice.revision;
  useEffect(() => {
    if (stale && !loading && !error) refresh();
  }, [stale, loading, error, refresh]);
  if (error)
    return (
      <ErrorBanner
        message={error}
        onRetry={() => {
          reload();
          refresh();
        }}
      />
    );
  return data ? (
    <Detail room={room} reload={reload} data={data} refreshing={stale || loading} key={data.info.edition} />
  ) : (
    <span role="status">{tr("正在读取版本…")}</span>
  );
}

export function Exchanges({ room, reload }: Props) {
  const [params, update] = useSearchParams();
  const focused = params.get("exchange");
  const member = (id: string) => room.members.find((m) => m.id === id)?.name;
  if (!room.exchanges?.length && !focused) return null;
  return (
    <section className="up-card ws-exchange up-stack" aria-label={tr("分享与交接")}>
      <h2>{tr("分享与交接")}</h2>
      {focused && !room.exchanges.some((v) => v.id === focused) && (
        <span role="status">{tr("分享已结束，当前项目资料见下方。")}</span>
      )}
      {room.exchanges.map((n) => {
        const included = [n.sender, n.recipient].includes(room.info.membership);
        const current = n.id === focused;
        return (
          <article key={n.id} className="up-stack up-divider">
            <div className="up-row up-spread">
              <strong>
                {purpose[n.kind] ?? tr("历史分享")}{tr(" · 第 {0} 版 · {1}", n.edition, stage[n.state])}
              </strong>
              {included && (
                <button className="up-link" onClick={() => update(current ? {} : { exchange: n.id })}>
                  {current ? tr("收起") : tr("打开分享")}
                </button>
              )}
            </div>
            <span>
              {member(n.sender)} → {member(n.recipient)}
            </span>
            {current && included && <Open room={room} notice={n} reload={reload} />}
          </article>
        );
      })}
    </section>
  );
}
