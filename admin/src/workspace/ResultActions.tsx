import { lazy, Suspense, useState } from "react";
import type { Message } from "@/types";
import "./documents.css";
const ShareResult = lazy(() => import("./Exchange").then((m) => ({ default: m.ShareResult })));
const DocumentExport = lazy(() => import("./Documents").then((m) => ({ default: m.DocumentExport })));

export function ResultActions({
  message,
  edition,
  close,
  share,
  documents,
}: {
  share: boolean;
  documents: boolean;
  message: Message;
  edition?: number;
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
      <section className="ws-result-options" aria-label="交付">
        {edition && <strong>第 {edition} 版</strong>}
        {share && <button type="button" aria-pressed={action === "share"} onClick={() => select("share")}>分享与交接</button>}
        {documents && <button type="button" aria-pressed={action === "export"} onClick={() => select("export")}>
          发送文档
        </button>}
        <button type="button" onClick={close}>收起</button>
      </section>
      <Suspense fallback={<p role="status">正在准备…</p>}>
        {share && action === "share" && <ShareResult origin={message.turn_id ?? message.id} />}
        {documents && action === "export" && <DocumentExport message={message} />}
      </Suspense>
    </div>
  );
}
