import { getLocale, tr } from "@/i18n";
import { useNavigate } from "react-router-dom";
import { api } from "@/api";
import type { ConversationRoutines } from "@/api-types/ConversationRoutines";
import { useAuth } from "@/auth";
import { Button, ErrorBanner } from "@/components/ui";
import { useAsync } from "@/hooks";
import type { Job } from "@/types";
import { draftStore } from "@/workspace/drafts";
import { useAction } from "@/workspace/useAction";

export function JobGaps({ job, conversation }: { job: Job; conversation: string }) {
  const { me, token } = useAuth();
  const navigate = useNavigate();
  const list = useAsync(
    signal => api.get<ConversationRoutines>(`/v1/conversations/${conversation}/routines`, token!, undefined, signal),
    [conversation, token],
  );
  const { run, busy, error } = useAction(list.reload);
  const gap = list.data?.gaps.find(item => item.job_id === job.id);
  if (!gap) return null;
  const local = (date: string) => new Date(date).toLocaleString(getLocale(), {
    timeZone: job.timezone, dateStyle: "medium", timeStyle: "short", hour12: false,
  });
  const range = tr("{0} 至 {1}（{2}）", local(gap.first_at), local(gap.through_at), job.timezone);
  return (
    <div className="mb-3 grid gap-2 text-[13px]">
      <span>{tr("错过")}{gap.missed < 0 ? tr("多个时段") : tr(" {0} 次", gap.missed)} · {range}</span>
      <div className="flex flex-wrap gap-2">
        <Button type="button" variant="utility" size="sm" disabled={busy} onClick={() => {
          const store = draftStore(me!, "chat:" + conversation);
          const previous = store.read().text;
          store.patch({ text: [previous, tr("补办「{0}」{1}\n{2}", job.name, range, job.prompt)].filter(Boolean).join("\n\n"), caret: undefined });
          navigate("/conversations/" + conversation);
        }}>{tr("起草补办要求")}</Button>
        <Button type="button" variant="ghost" size="sm" disabled={busy}
          onClick={() => run(() => api.post(`/v1/jobs/${job.id}/gaps`, token!, { through_at: gap.through_at }))}>
          {tr("已处理这段时间")}
        </Button>
      </div>
      {error && <ErrorBanner message={error} />}
    </div>
  );
}
