import { tr } from "@/i18n";
import { lazy, Suspense, useState } from "react";
import { useNavigate } from "react-router-dom";
import { api } from "@/api";
import { useAuth } from "@/auth";
import { invalidate } from "@/hooks";
import type { NewBoard } from "@/api-types/NewBoard";
import type { TaskBoard } from "@/api-types/TaskBoard";
import { namedAssignments } from "./delegationDraft";
import { slashCommand } from "./slashCommands";
import { useWorkspace } from "./WorkspaceContext";
import type { useDraft } from "./useDraft";
import type { DraftFile } from "./drafts";

const Plan = lazy(() => import("./Delegation").then((m) => ({ default: m.Plan })));
const Progress = lazy(() => import("./Delegation").then((m) => ({ default: m.Progress })));
export const askPrefix = "collaboration-ask-";

export function Delegated({ chat, board, refresh }: { chat: string; board: string; refresh: () => void }) {
  return (
    <Suspense fallback={<p role="status">{tr("正在读取协作进度…")}</p>}>
      <Progress chat={chat} board={board} refresh={refresh} />
    </Suspense>
  );
}
type Inputs = {
  id?: string;
  bot?: string;
  store: ReturnType<typeof useDraft>["store"];
  text: string;
  files: DraftFile[];
  available: boolean;
  refresh?: () => void;
};
export function useDelegation({ id, bot, store, text, files, available, refresh }: Inputs) {
  const { me, token } = useAuth();
  const { bots } = useWorkspace();
  const navigate = useNavigate();
  const [openSource, setOpenSource] = useState<string>();
  const list = bots.filter((b) => !b.archived_at);
  const source = JSON.stringify([id, bot, text, files.map((f) => f.id)]);
  const enabled = !!(me?.bot_teams_enabled && me.capabilities.includes("team_boards") && bot && available);
  const eligible = enabled && !!text.trim() && !slashCommand(text);
  const named = eligible ? namedAssignments(text, list) : [];
  const discussion = /什么是|是什么意思|如何使用|怎么用|怎么理解|讲解|解释|介绍一下|无需|不用|不要|取消协作/.test(text);
  const suggest = !discussion && (named.length > 0 ||
    /独立复核|独立审查|分别负责|并行分析|分工|多位助手|协作完成|分别分析|分头|同时检查|交叉验证|多角度/.test(text));
  const show = eligible && suggest;
  const open = show && openSource === source;
  const choose = (open: boolean) => {
    setOpenSource(open ? source : undefined);
    if (!open)
      requestAnimationFrame(() => document.querySelector<HTMLTextAreaElement>(".ws-composer-row textarea")?.focus());
  };
  const panel = !show ? null : open ? (
    <Suspense fallback={<p role="status">{tr("正在准备分工…")}</p>}>
      <Plan
        key={source}
        bots={list}
        named={named}
        bot={bot!}
        source={text}
        files={files}
        close={() => choose(false)}
        create={async (plan: NewBoard, chat?: string) => {
          if (!store.active()) throw Error(tr("请在当前账号打开对话"));
          if (!chat)
            return (
              await api.post<{ id: string }>("/v1/conversations", token!, { title: plan.goal.slice(0, 60), bot_id: bot })
            ).id;
          await api.post<TaskBoard>("/v1/conversations/" + chat + "/delegations", token!, plan);
          if (store.active()) {
            const current = store.read();
            if (current.text === text && JSON.stringify(current.files ?? []) === JSON.stringify(files)) store.write({});
            invalidate("conversations");
            setOpenSource(undefined);
            if (id) refresh?.();
            else navigate("/conversations/" + chat);
          }
          return chat;
        }}
        chat={id}
      />
    </Suspense>
  ) : (
    <div className="ws-unsent ws-draft-action">
      <button type="button" onClick={() => choose(true)}>
        {tr("安排协作")}
      </button>
    </div>
  );
  return { panel, open };
}
