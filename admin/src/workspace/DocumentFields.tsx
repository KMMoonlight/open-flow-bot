import { tr } from "@/i18n";
import { useState } from "react";
import { Link } from "react-router-dom";
import { duplicateLabels } from "./duplicateLabels";
import { api, formatDate } from "@/api";
import { useAuth } from "@/auth";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Input } from "@/components/ui";
import type { StoredFile } from "@/types";
import type { ReportLink } from "@/api-types/ReportLink";
import { useAction } from "./useAction";

import "./documents.css";

const reports = "/v1/reports";
export const folderLabel = (l: ReportLink) =>
  l.kind === "webdav" ? `WebDAV · ${l.account} / ${l.scope}` : tr("模拟群 · {0}", l.scope);

export function DocumentConnection({
  service,
  bot,
  row,
  done,
  close,
}: {
  service?: string | null;
  bot: string;
  row?: ReportLink;
  done: (v: ReportLink) => void;
  close: () => void;
}) {
  const { token } = useAuth();
  const [account, identify] = useState(row?.account ?? "");
  const [scope, folder] = useState(row?.scope ?? "");
  const [secret, authorize] = useState("");
  const { busy, run, error } = useAction();
  const connect = () =>
    run(async () => {
      const l = await api.post<ReportLink>(reports + "/connections", token!, {
        action: "connect",
        account,
        scope,
        bot_id: bot,
        kind: "webdav",
        token: secret,
        id: row?.id,
        revision: row?.revision,
      });
      authorize("");
      done(l);
    });
  return (
    <section className="up-stack ws-doc-connection">
      {service ? (
        <>
          <strong>WebDAV · {service}</strong>
          <label className="up-field">
            {tr("文档目录")}
            <Input
              autoComplete="off"
              placeholder={tr("团队/周报")}
              disabled={!!row}
              value={scope}
              onChange={(e) => folder(e.target.value)}
            />
          </label>
          <label className="up-field">
            {tr("服务账号")}
            <Input autoComplete="off" disabled={!!row} value={account} onChange={(e) => identify(e.target.value)} />
          </label>
          <label className="up-field">
            {tr("应用密码")}
            <Input type="password" autoComplete="new-password" value={secret} onChange={(e) => authorize(e.target.value)} />
          </label>
          <div className="up-row">
            <Button type="button" loading={busy} disabled={!bot || !account || !scope || !secret} onClick={connect}>
              {tr("连接文档目录")}
            </Button>
            <Button type="button" onClick={close}>
              {tr("取消")}
            </Button>
          </div>
        </>
      ) : (
        <p>{tr("请管理员配置 WebDAV 服务后连接文档。")}</p>
      )}
      {error && <ErrorBanner message={error} />}
    </section>
  );
}

export function DocumentFiles({ ids, set }: { ids: string[]; set: (ids: string[]) => void }) {
  const { token } = useAuth();
  const [open, show] = useState(false);
  const list = useAsync(
    (signal) => (open ? api.get<StoredFile[]>("/v1/files", token!, undefined, signal) : Promise.resolve(null)),
    [open, token]
  );
  const files = list.data ?? [];
  const names = duplicateLabels(files.map(file => file.name));
  const dated = (file: StoredFile) => JSON.stringify([file.name, formatDate(file.created_at)]);
  const collisions = duplicateLabels(files.filter(file => names.has(file.name)).map(dated));
  return (
    <details onToggle={(e) => show(e.currentTarget.open)}>
      <summary>{tr("选择附件")}{ids.length > 0 && " · "+ids.length+tr(" 份")}</summary>
      {list.error && <ErrorBanner message={list.error} />}
      {files.map((f) => (
        <label key={f.id} className="up-check">
          <input
            type="checkbox"
            checked={ids.includes(f.id)}
            disabled={!ids.includes(f.id) && ids.length >= 16}
            onChange={(e) => set(e.target.checked ? [...ids, f.id] : ids.filter((id) => id !== f.id))}
          />
          {f.name}
          {names.has(f.name) && <small>{formatDate(f.created_at)}{collisions.has(dated(f)) && " · " + f.id.slice(-6)}</small>}
        </label>
      ))}
      {list.data && !list.data.length && (
        <Link className="up-link" to="/files">
          {tr("添加文件")}
        </Link>
      )}
    </details>
  );
}
