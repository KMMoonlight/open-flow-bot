import { useEffect, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { ArrowRight, Paperclip, RefreshCw, X } from "lucide-react";
import { useAuth } from "@/auth";
import { api, formatBytes, formatDate, formatRelative } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Button, ErrorBanner, useToast } from "@/components/ui";
import type { Transfers } from "@/api-types/Transfers";
import type { TransferNote } from "@/api-types/TransferNote";
import type { TransferredDraft } from "@/api-types/TransferredDraft";
import { useAction } from "./useAction";
import { useWorkspace } from "./WorkspaceContext";
import { botName } from "./BotAvatar";
import { draftStore, type DraftStore } from "./drafts";
import { prepareFiles } from "./materials";
import "./receive.css";

const copies = "/v1/drafts/transfers";
type Pending<T> = { text: string; files: T[]; until?: number };
type Preview = Pending<Pick<File, "name" | "size">>;

function incoming<T>(share: "preview" | "consume" | "discard", id: string, user: string) {
  return new Promise<Pending<T> | null>((resolve, reject) => {
    if (!("serviceWorker" in navigator)) {
      resolve(null);
      return;
    }
    const ch = new MessageChannel();
    const timer = setTimeout(() => {
      ch.port1.close();
      resolve(null);
    }, 5000);
    ch.port1.onmessage = (e) => {
      clearTimeout(timer);
      ch.port1.close();
      resolve(e.data);
    };
    void navigator.serviceWorker.ready.then((reg) => reg.active?.postMessage({ share, id, user }, [ch.port2])).catch(reject);
  });
}

function merge(store: DraftStore, text: string, count: number) {
  if (!store.active()) throw new Error("请重新打开接续页面。");
  const d = store.read();
  if (d.pending || d.edit) throw new Error("请先在原对话完成当前编辑或核对发送结果。");
  if ((d.files?.length ?? 0) + count > 16) throw new Error("合并后每条消息可带 16 个文件，请分次添加。");
  const result = [d.text, text].filter(Boolean).join("\n\n");
  if ([...result].length > 32000) throw new Error("合并后的内容较长，请分次加入对话。");
  return result;
}
const urlFor = (bot: string, chat?: string | null) =>
  chat ? "/conversations/" + encodeURIComponent(chat) : "/?bot=" + encodeURIComponent(bot);

function TransfersList() {
  const { me, token } = useAuth();
  const { data, error, loading, reload } = useAsync(
    (signal) => api.get<Transfers>(copies, token!, undefined, signal),
    [token]
  );
  const act = useAction();
  const navigate = useNavigate();
  const toast = useToast();
  useEffect(() => {
    function refresh() {
      if (!document.hidden) reload();
    }
    document.addEventListener("visibilitychange", refresh);
    return () => document.removeEventListener("visibilitychange", refresh);
  }, [reload]);
  function receive(row: TransferNote) {
    const store = draftStore(me!, row.conversation_id ? "chat:" + row.conversation_id : "home:" + row.bot_id);
    void act.run(async () => {
      const path = copies + "/" + row.id;
      const value = await api.post<TransferredDraft>(path, token!);
      if (value.conversation_id !== row.conversation_id || value.bot_id !== row.bot_id || !store.active())
        throw new Error("请重新核对草稿来源。");
      const local = store.read();
      if (!local.received?.includes(row.id)) {
        const add = value.files.filter((f) => !local.files?.some((a) => a.id === f.id));
        const text = merge(store, local.text === value.text ? "" : value.text, add.length);
        store.patch({
          text,
          files: [...(local.files ?? []), ...add.map((f) => ({ ...f, source: "跨设备" }))],
          caret: undefined,
          received: [...(local.received ?? []).slice(-9), row.id],
        });
      }
      if (!store.read().received?.includes(row.id)) throw new Error("请重新打开草稿。");
      try {
        await api.delete(path, token!);
      } catch {
        toast.push("已放入输入框，可在接续页面移除临时副本。");
      }
      if (store.active()) navigate(urlFor(row.bot_id, row.conversation_id), { replace: true });
    });
  }
  return (
    <section className="up-stack ws-transfers" aria-label="跨设备草稿">
      <div className="up-row up-spread">
        <h3>跨设备草稿</h3>
        <Button
          size="sm"
          disabled={loading || act.busy}
          icon={RefreshCw}
          onClick={() => {
            act.setError("");
            reload();
          }}
        >
          刷新草稿
        </Button>
      </div>
      {(error || act.error) && <ErrorBanner message={error || act.error} />}
      {data?.items.length === 0 && <p className="up-meta">在输入框的「＋」中选择「传到我的设备」，可在这里接续编辑。</p>}
      {data?.items.map((row) => (
        <div className="up-card up-stack" key={row.id}>
          <strong>
            {row.conversation_id ? "原对话" : "新对话"} · {row.title}
          </strong>
          <span>
            {row.mine ? "来自此设备" : "来自另一台设备"} · {row.chars} 字 · {row.files} 个文件 ·{" "}
            {formatRelative(row.created_at)}
          </span>
          <span className="up-meta">{row.busy ? "另一台设备正在接收" : "保留至 " + formatDate(row.expires_at)}</span>
          <div className="up-row">
            {data.enabled && (
              <Button size="sm" variant="primary" disabled={row.busy || act.busy} onClick={() => receive(row)}>
                接到输入框
              </Button>
            )}
            <Button
              size="sm"
              disabled={act.busy}
              onClick={() =>
                act.run(async () => {
                  await api.delete(copies + "/" + row.id, token!);
                  reload();
                })
              }
            >
              移除临时副本
            </Button>
          </div>
        </div>
      ))}
    </section>
  );
}

function IncomingForm({ initial, id }: { initial?: Preview | null; id: string }) {
  const { me, token } = useAuth();
  const { bots, botNames, conversations, activeBot, lastChat, loading, error, refresh } = useWorkspace();
  const navigate = useNavigate();
  const location = useLocation();
  const [value, set] = useState(initial?.text ?? "");
  const [uploads, add] = useState<File[]>([]);
  const [omitted, omit] = useState<number[]>([]);
  const [selected, choose] = useState("");
  const from = location.state?.draftScope;
  const retry = new URLSearchParams(location.search).get("retry");
  const act = useAction();
  const options = [
    ...bots.map((b) => ({ key: "home:" + b.id, bot: b.id, chat: null, title: "新对话 · " + botName(b, botNames) })),
    ...conversations.map((c) => ({
      key: "chat:" + c.id,
      bot: c.bot_id,
      chat: c.id,
      title:
        (lastChat?.id === c.id ? "最近 · " : "") +
        (c.title || "对话") +
        " · " +
        (botNames.get(c.bot_id) ?? "已归档助手"),
    })),
  ];
  const previous = selected || from;
  const target = previous
    ? options.find((v) => v.key === previous)
    : options.find((v) => v.key === "home:" + activeBot?.id) ?? options[0];
  const visible = initial?.files.filter((_, i) => !omitted.includes(i)) ?? [];
  const all = [...visible, ...uploads];
  const enabled = !!target && !loading && !error && !act.busy && !!(all.length || value.trim());
  function apply() {
    if (!target || !enabled) return;
    const store = draftStore(me!, target.key);
    void act.run(async () => {
      if (all.some((f) => f.size > 50 * 1024 * 1024)) throw new Error("请选择 50 MB 以内的文件。");
      if (all.length > 16 || all.reduce((n, f) => n + f.size, 0) > 100 * 1024 * 1024)
        throw new Error("每次分享可选 16 个文件，共 100 MB。");
      merge(store, value, all.length);
      const data = id ? await incoming<File>("consume", id, me!.user.id) : null;
      if (id && !data) throw new Error("这份分享已结束，请重新选择资料。");
      const items = [...(data?.files ?? []).filter((_, i) => !omitted.includes(i)), ...uploads];
      store.patch({ text: merge(store, value, items.length), caret: undefined });
      if (items.length) void prepareFiles(store, token!, items, "系统分享");
      navigate(urlFor(target.bot, target.chat), { replace: true });
    });
  }
  return (
    <section className="up-stack ws-share-form">
      {error && <ErrorBanner message={error} onRetry={refresh} />}
      {retry && (
        <p role="status">
          {retry === "size" ? "每次分享可选 16 个文件、共 100 MB，每个文件最多 50 MB。" : "请在这里重新选择文件或粘贴文字。"}
        </p>
      )}
      <label>
        放入草稿
        <select
          aria-label="选择助手或对话"
          value={target?.key ?? ""}
          disabled={loading || act.busy}
          onChange={(e) => choose(e.target.value)}
        >
          {!target && <option value="">选择可用的助手或对话</option>}
          {options.map((o) => (
            <option key={o.key} value={o.key}>
              {o.title}
            </option>
          ))}
        </select>
      </label>
      <textarea
        aria-label="分享内容"
        readOnly={act.busy}
        rows={4}
        placeholder="粘贴链接、消息或补充要求"
        value={value}
        onChange={(e) => set(e.target.value)}
      />
      {all.map((file, i) => (
        <div className="up-row ws-shared-file" key={i}>
          <span>
            {file.name} · {formatBytes(file.size)}
          </span>
          <button
            type="button"
            disabled={act.busy}
            aria-label={"移除 " + file.name}
            onClick={() => {
              if (i < visible.length) omit([...omitted, initial!.files.indexOf(visible[i])]);
              else add(uploads.filter((_, j) => j !== i - visible.length));
            }}
          >
            <X size={16} strokeWidth={1.5} />
          </button>
        </div>
      ))}
      <div className="up-row up-spread">
        <label className="ws-share-add">
          <Paperclip size={16} strokeWidth={1.5} />
          添加文件
          <input
            type="file"
            disabled={act.busy}
            multiple
            aria-label="添加分享文件"
            onChange={(e) => {
              add([...uploads, ...Array.from(e.target.files ?? [])]);
              e.target.value = "";
            }}
          />
        </label>
        <Button variant="primary" icon={ArrowRight} loading={act.busy} disabled={!enabled} onClick={apply}>
          放入输入框
        </Button>
      </div>
      {act.error && <ErrorBanner message={act.error} />}
      {id && (
        <div className="up-row up-spread">
          <small>本机保留至 {formatDate(new Date(initial!.until!).toISOString())}</small>
          <button
            type="button"
            className="up-link"
            onClick={() =>
              act.run(async () => {
                await incoming("discard", id, me!.user.id);
                navigate("/share", { replace: true });
              })
            }
          >
            清除本次分享
          </button>
        </div>
      )}
    </section>
  );
}

export default function Receive() {
  const { me } = useAuth();
  useDocumentTitle("接续与分享");
  const hash = useLocation().hash.slice(1);
  const id = /^[a-f0-9-]{36}$/.test(hash) ? hash : "";
  const user = me!.user.id;
  const { data, error, loading } = useAsync(
    () => (id ? incoming<Pick<File, "name" | "size">>("preview", id, user) : Promise.resolve(null)),
    [id, user]
  );
  const transfer = me?.capabilities.some((v) => ["draft_transfer", "transfer_history"].includes(v));
  return (
    <div className="up-page ws-receive">
      <h1>接续与分享</h1>
      <p className="up-meta">当前账号 · {me?.user.name}</p>
      {id && loading ? (
        <p role="status">正在接收分享…</p>
      ) : (
        <>
          {id && (!data || error) && <p role="status">本次分享已结束，可在这里重新添加资料。</p>}
          {transfer && !id && <TransfersList />}
          <IncomingForm key={id} initial={data} id={data ? id : ""} />
        </>
      )}
    </div>
  );
}
