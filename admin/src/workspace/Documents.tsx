import { tr } from "@/i18n";
import { useState } from "react";
import { Link } from "react-router-dom";
import { api, formatDate } from "@/api";
import { useAuth } from "@/auth";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Input, Select, Textarea } from "@/components/ui";
import type { Conversation, Message } from "@/types";
import type { ReportCenter } from "@/api-types/ReportCenter";
import type { ReportLink } from "@/api-types/ReportLink";
import type { ReportDraft } from "@/api-types/ReportDraft";
import type { DocumentText } from "@/api-types/DocumentText";
import { useWorkspace } from "./WorkspaceContext";
import { useAction } from "./useAction";
import { Draft } from "./Reports";
import type { AddFiles } from "./materials";
import { DocumentFiles, DocumentConnection, folderLabel } from "./DocumentFields";
import "./documents.css";

const reports = "/v1/reports";
function ChooseFolder({
  data,
  bot,
  onChoose,
  selected,
  reload,
}: {
  data: ReportCenter;
  bot: string;
  selected?: ReportLink;
  onChoose: (id: string) => void;
  reload: () => void;
}) {
  const [connect, show] = useState<boolean>();
  const options = data.links.filter((l) => l.kind === "webdav" && l.bot_id === bot && l.active);
  return (
    <>
      {!!options.length && (
        <label className="up-field">
          {tr("接收目录与账号")}
          <Select aria-label={tr("文档位置")} value={selected?.id ?? ""} onChange={(e) => onChoose(e.target.value)}>
            <option value="">{tr("选择文档目录")}</option>
            {options.map((l) => (
              <option key={l.id} value={l.id}>
                {folderLabel(l)}
              </option>
            ))}
          </Select>
        </label>
      )}
      {selected && (
        <small>
          {selected.service}
          {selected.scope} · {selected.account}
        </small>
      )}
      {connect ?? !options.length ? (
        <DocumentConnection
          service={data.documents}
          bot={bot}
          done={(l) => {
            onChoose(l.id);
            show(false);
            reload();
          }}
          close={() => show(false)}
        />
      ) : (
        <button type="button" className="up-link" onClick={() => show(true)}>
          {options.length ? tr("连接其他目录") : tr("连接文档目录")}
        </button>
      )}
    </>
  );
}

function useFolders() {
  const { token } = useAuth();
  const center = useAsync((signal) => api.get<ReportCenter>(reports, token!, undefined, signal), [token]);
  const [id, choose] = useState<string>();
  return { token: token!, center, id, choose };
}

export function DocumentImport({ add, close }: { add: AddFiles; close: () => void }) {
  const { token, center, id, choose } = useFolders();
  const { activeBot } = useWorkspace();
  const [name, edit] = useState("");
  const [result, set] = useState<{ key: string; file: DocumentText }>();
  const { run, error, busy } = useAction();
  const bot = activeBot?.id;
  const links = center.data?.links.filter((l) => l.bot_id === bot && l.kind === "webdav" && l.active) ?? [];
  const source = id === undefined ? links[0] : links.find((l) => l.id === id);
  const key = JSON.stringify([bot, source?.id, source?.revision, name]);
  const preview = result?.key === key ? result.file : undefined;
  const excerpt = preview?.text.slice(0, 1200).replace(/[\uD800-\uDBFF]$/, "");
  const read = () =>
    run(async () => {
      if (source && name.trim())
        set({
          key,
          file: await api.post<DocumentText>("/v1/documents/read", token, {
            link: source.id,
            revision: source.revision,
            file: name,
          }),
        });
    });
  return (
    <div
      className="ws-doc-import up-stack"
      role="region"
      aria-label={tr("读取云端文档")}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing) return;
        if (e.key === "Escape") {
          close();
          e.stopPropagation();
        }
        if (e.key === "Enter" && e.target instanceof HTMLInputElement) {
          e.preventDefault();
          e.stopPropagation();
          if (e.target.name === "dav-file") void read();
        }
      }}
    >
      <div className="up-row up-spread">
        <strong>{tr("云端文档")}</strong>
        <button type="button" onClick={close}>
          {tr("收起")}
        </button>
      </div>
      {!bot && (
        <Link className="up-link" to="/bots">
          {tr("选择可用助手")}
        </Link>
      )}
      {center.data && bot && (
        <ChooseFolder
          data={center.data}
          bot={bot}
          selected={source}
          onChoose={(v) => {
            choose(v);
            set(undefined);
          }}
          reload={center.reload}
        />
      )}
      {source && (
        <>
          <label className="up-field">
            {tr("文件名")}
            <Input
              name="dav-file"
              placeholder={tr("会议纪要.md")}
              disabled={busy}
              value={name}
              onChange={(e) => {
                edit(e.target.value);
                set(undefined);
              }}
            />
          </label>
          {preview ? (
            <>
              <pre className="up-body">{excerpt}</pre>
              {excerpt !== preview.text && <p className="up-meta" role="status">{tr("仅预览开头，加入草稿时包含全部已读取内容。")}</p>}
              <Button
                type="button"
                onClick={() => {
                  add([new File([preview.text], preview.name, { type: "text/plain" })], "云端文档");
                  close();
                }}
              >
                {tr("添加到草稿")}
              </Button>
            </>
          ) : (
            <Button type="button" loading={busy} disabled={!name} onClick={read}>
              {tr("读取预览")}
            </Button>
          )}
        </>
      )}
      {(error || center.error) && <ErrorBanner message={error || center.error!} />}
    </div>
  );
}

export function DocumentExport({ message }: { message: Message }) {
  const { center, id, choose, token } = useFolders();
  const [body, edit] = useState(message.content);
  const [files, setFiles] = useState<string[]>([]);
  const [active, select] = useState("");
  const { run, error, busy } = useAction(center.reload);
  const chat = useAsync(
    (signal) => api.get<Conversation>("/v1/conversations/" + message.conversation_id, token, undefined, signal),
    [message.conversation_id, token]
  );
  const bot = chat.data?.bot_id;
  const options = center.data?.links.filter((l) => l.kind === "webdav" && l.active && l.bot_id === bot) ?? [];
  const link = id === undefined ? options[0] : options.find((l) => l.id === id);
  const history = center.data?.drafts.filter((d) => d.chat?.turn === message.turn_id) ?? [];
  const d = active === "_new" ? undefined : active ? history.find((v) => v.id === active) : history[0];
  const save = () =>
    run(async () => {
      if (!link) return;
      const draft = await api.post<ReportDraft>("/v1/documents/drafts", token, {
        turn: message.turn_id,
        target: link.id,
        target_revision: link.revision,
        body,
        files,
      });
      select(draft.id);
    });
  return (
    <div className="up-stack">
      {center.data && bot && (
        <>
          <div className="up-row up-spread">
            {history.length > 0 && (
              <Select aria-label={tr("投递记录")} value={d?.id ?? "_new"} onChange={(e) => select(e.target.value)}>
                {history.map((v) => (
                  <option value={v.id} key={v.id}>
                    {tr("{0} · 第 {1} 版 · {2}", v.repo, v.approved_version ?? v.revision, formatDate(v.checked_at))}
                  </option>
                ))}
                <option value="_new">{tr("另存为新草稿")}</option>
              </Select>
            )}
          </div>
          {d ? (
            <Draft key={d.id + ":" + d.revision} data={center.data} d={d} reload={center.reload} />
          ) : (
            <>
              <ChooseFolder data={center.data} bot={bot} selected={link} onChoose={choose} reload={center.reload} />
              <label className="up-field">
                {tr("文档正文")}
                <Textarea rows={5} value={body} onChange={(e) => edit(e.target.value)} />
              </label>
              <DocumentFiles ids={files} set={setFiles} />
              <div>
                <Button type="button" disabled={!link || !body.trim()} loading={busy} onClick={save}>
                  {tr("保存草稿")}
                </Button>
              </div>
            </>
          )}
        </>
      )}
      {history.length > 0 && (
        <div>
          <Link to="/files/deliveries" className="up-link">
            {tr("全部文档投递")}
          </Link>
        </div>
      )}
      {(error || center.error || chat.error) && (
        <ErrorBanner message={error || center.error || chat.error!} onRetry={center.reload} />
      )}
    </div>
  );
}
