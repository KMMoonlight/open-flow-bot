import { lazy, Suspense, useState } from "react";
import type { Message } from "@/types";
import "./documents.css";
const ShareResult = lazy(() => import("./Exchange").then((m) => ({ default: m.ShareResult })));
const DocumentExport = lazy(() => import("./Documents").then((m) => ({ default: m.DocumentExport })));

export function ResultActions({
  message,
  edition,
  close,
  inspect,
  share,
  documents,
}: {
  inspect?: () => void;
  share: boolean;
  documents: boolean;
  message: Message;
  edition: number;
  close: () => void;
}) {
  const [action, select] = useState("");
  return (
    <div
      className="ws-result-actions"
      role="region"
      aria-label="成果操作"
      onKeyDown={(e) => {
        if (e.key === "Escape" && !e.nativeEvent.isComposing) {
          e.stopPropagation();
          close();
        }
      }}
    >
      <div className="ws-result-options">
        <header>
          <strong>第 {edition} 版</strong>
          {inspect && <button type="button" onClick={() => { close(); inspect(); }}>执行详情</button>}
          <button type="button" onClick={close}>收起</button>
        </header>
        {(share || documents) && <section aria-label="交付">
          {share && <button type="button" aria-pressed={action === "share"} onClick={() => select("share")}>分享与交接</button>}
          {documents && <button type="button" aria-pressed={action === "export"} onClick={() => select("export")}>
            发送文档
          </button>}
        </section>}
      </div>
      <Suspense fallback={<p role="status">正在准备…</p>}>
        {share && action === "share" && <ShareResult origin={message.turn_id ?? message.id} />}
        {documents && action === "export" && <DocumentExport message={message} />}
      </Suspense>
    </div>
  );
}
