import { tr } from "@/i18n";
import { useState } from "react";
import { Check, Search, X } from "lucide-react";
import { FilePages, useFilePage } from "./FileList";
import { formatBytes, formatRelative } from "@/api";
import { useAuth } from "@/auth";
import type { StoredFile } from "@/types";
import type { AddFiles } from "./materials";
import type { DraftFile } from "./drafts";
import { ErrorBanner } from "@/components/ui";

export function SavedFiles({ current, add, close }: { current: DraftFile[]; add: AddFiles; close: () => void }) {
  const { token } = useAuth();
  const [page, go] = useState(0);
  const [query, setQuery] = useState("");
  const [picked, setPicked] = useState<StoredFile[]>([]);
  const files = useFilePage(token!, query, page);
  const list = files.rows;
  return (
    <section className="ws-saved-files" aria-label={tr("从我的文件添加")}>
      <div>
        <Search size={16} strokeWidth={1.5} />
        <input
          aria-label={tr("查找已上传文件")}
          autoFocus
          value={query}
          placeholder={tr("搜索我的文件")}
          onChange={e => { setQuery(e.target.value); go(0); }}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.preventDefault();
          }}
        />
        <button type="button" onClick={close} aria-label={tr("收起我的文件")}>
          <X size={16} strokeWidth={1.5} />
        </button>
      </div>
      {files.loading ? (
        <p role="status">{tr("正在读取文件…")}</p>
      ) : files.error ? (
        <ErrorBanner message={files.error} onRetry={files.reload} />
      ) : (
        <div className="ws-saved-list">
          {list.map((f) => {
            const ready = current.some((a) => a.id === f.id),
              selected = picked.some((a) => a.id === f.id);
            return (
              <button
                type="button"
                key={f.id}
                aria-pressed={selected || ready}
                disabled={ready || (!selected && picked.length + current.length >= 16)}
                onClick={() => setPicked(selected ? picked.filter((v) => v.id !== f.id) : [...picked, f])}
              >
                <span>
                  {f.name}
                  <small>
                    {formatBytes(f.size)} · {formatRelative(f.created_at)}
                  </small>
                </span>
                {(ready || selected) && <Check size={16} strokeWidth={1.5} />}
              </button>
            );
          })}
          {!list.length && <p>{query ? tr("换个文件名试试") : tr("可从本机选择文件")}</p>}
        </div>
      )}
      {!files.loading && !files.error && <FilePages page={page} more={files.more} go={go} />}
      <button
        type="button"
        className="ws-add-saved"
        disabled={!picked.length || picked.length + current.length > 16}
        onClick={() => {
          add(picked, "我的文件");
          close();
        }}
      >
        {tr("添加所选{0}", picked.length ? `（${picked.length}）` : "")}
      </button>
    </section>
  );
}
