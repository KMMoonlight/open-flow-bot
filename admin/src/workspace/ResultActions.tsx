import { lazy, Suspense, useState } from "react";
import { useAuth } from "@/auth";
import type { Message } from "@/types";
import type { ReuseContext } from "./Reuse";
import { userText } from "./messageText";
import "./documents.css";
const ShareResult = lazy(() => import("./Exchange").then((m) => ({ default: m.ShareResult })));
const RecipeEditor = lazy(() => import("./Reuse").then((m) => ({ default: m.RecipeEditor })));
const Preference = lazy(() => import("./Reuse").then((m) => ({ default: m.Preference })));
const Routines = lazy(() => import("./Routines"));
const DocumentExport = lazy(() => import("./Documents").then((m) => ({ default: m.DocumentExport })));

export function ResultActions({
  message,
  edition,
  close,
  context,
  quote,
  inspect,
  exportable,
}: {
  quote?: () => void;
  inspect?: () => void;
  exportable: boolean;
  context?: ReuseContext;
  message: Message;
  edition: number;
  close: () => void;
}) {
  const { me } = useAuth();
  const [action, select] = useState("");
  const delivery = !!me?.capabilities.includes("report_delivery");
  const share = exportable && me?.capabilities.includes("project_sharing") && message.content;
  const documents = exportable && message.turn_id && me?.capabilities.includes("webdav_documents");
  const reuse = context && {
    ...context,
    insert: (s: string) => {
      close();
      context.insert(s);
    },
  };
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
        {(quote || context) && <section aria-label="复用回复">
          <h3>再用这条回复</h3>
          {quote && <button type="button" onClick={() => { close(); quote(); }}>引用回复</button>}
          {context && <>
            <button type="button" aria-pressed={action === "once"} onClick={() => select("once")}>再做一次</button>
            <button type="button" aria-pressed={action === "skill"} onClick={() => select("skill")}>保存为技能</button>
          </>}
        </section>}
        {context && <section aria-label="偏好与计划">
          <h3>以后也这样做</h3>
          {me?.capabilities.includes("memory_control") && <button type="button" aria-pressed={action === "preference"}
            onClick={() => select("preference")}>记住偏好</button>}
          <button type="button" aria-pressed={action === "plan"} onClick={() => select("plan")}>创建计划</button>
        </section>}
        {(share || documents) && <section aria-label="交付">
          <h3>交给其他人或服务</h3>
          {share && <button type="button" aria-pressed={action === "share"} onClick={() => select("share")}>分享与交接</button>}
          {documents && <button type="button" aria-pressed={action === "export"} onClick={() => select("export")}>
            {delivery ? "发送文档" : "整理文档草稿"}
          </button>}
        </section>}
      </div>
      <Suspense fallback={<p role="status">正在准备…</p>}>
        {reuse && (action === "once" || action === "skill") && (
          <RecipeEditor key={action} context={reuse} message={message} save={action === "skill"} />
        )}
        {reuse && action === "preference" && <Preference context={reuse} />}
        {reuse && action === "plan" && (
          <Routines
            id={message.conversation_id}
            botName={reuse.botName}
            ask={reuse.source ? userText(reuse.source.content, reuse.source.attachments) : ""}
            insert={reuse.insert}
          />
        )}
        {share && action === "share" && <ShareResult origin={message.turn_id ?? message.id} />}
        {documents && action === "export" && <DocumentExport message={message} edition={edition} delivery={delivery} />}
      </Suspense>
    </div>
  );
}
