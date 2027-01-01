import { tr, translateLabel } from "@/i18n";

type Exchange = {
  from: { name: string };
  to: { name: string };
  message: string;
  reply?: string;
  error?: string;
  answer?: boolean;
};

export function DiscussionRecord({ content }: { content: string }) {
  let data: { exchanges?: Exchange[]; undelivered?: number; error?: string };
  try {
    data = JSON.parse(content);
  } catch {
    return null;
  }
  const rows = Array.isArray(data?.exchanges) ? data.exchanges : [];
  return <div className="ws-discussion">
    <ol>{rows.map((row, index) => {
      if (typeof row?.from?.name !== "string" || typeof row?.to?.name !== "string") return null;
      return <li key={index}>
        <strong>{row.from.name} → {row.to.name}</strong>
        {row.answer ? <span> · {tr("返回答复")}</span> : typeof row.message === "string" && <p>{row.message}</p>}
        {typeof row.reply === "string" && <p><strong>{row.to.name}</strong> · {row.reply}</p>}
        {typeof row.error === "string" && <p>{translateLabel(row.error)}</p>}
      </li>;
    })}</ol>
    {typeof data?.undelivered === "number" && data.undelivered > 0 && <p>{tr("有 {0} 条消息未送达", data.undelivered)}</p>}
    {typeof data?.error === "string" && <p>{translateLabel(data.error)}</p>}
  </div>;
}
