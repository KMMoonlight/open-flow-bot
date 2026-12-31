import { ArrowUpRight } from "lucide-react";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import { useAuth } from "@/auth";
import type { StartView } from "@/api-types/StartView";
import { useWorkspace } from "./WorkspaceContext";

export function StartOptions({ fileCount }: { fileCount: number }) {
  const { token, me } = useAuth();
  const { activeBot } = useWorkspace();
  const bot = activeBot?.id;
  const info = useAsync(
    (signal) => api.get<StartView>("/v1/workspace/start", token!, { bot_id: bot }, signal),
    [token, bot],
  );
  return (
    <>
      <h1>{fileCount ? "处理这些资料" : "开始一项工作"}</h1>
      {info.data && !info.data.ready ? (
        <p>
          {me?.user.role === "admin" ? (
            <a className="ws-primary-link" href="/admin/models">
              连接模型后开始对话 <ArrowUpRight size={16} strokeWidth={1.5} />
            </a>
          ) : (
            "可先起草内容，联系管理员连接模型后发送"
          )}
        </p>
      ) : fileCount ? (
        <p>已选 {fileCount} 份资料</p>
      ) : activeBot?.description ? (
        <p>{activeBot.description}</p>
      ) : null}
    </>
  );
}
