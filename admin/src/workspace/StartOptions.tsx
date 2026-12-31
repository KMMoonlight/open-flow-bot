import { useState } from "react";
import { Link } from "react-router-dom";
import { ArrowUpRight, ChevronDown, Code2, FileText, FolderOpen, ListChecks, Search, Split } from "lucide-react";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import { useAuth } from "@/auth";
import { ErrorBanner } from "@/components/ui";
import type { StartView } from "@/api-types/StartView";
import { useWorkspace } from "./WorkspaceContext";

const ideas = [
  { icon: FileText, label: "整理纪要", text: "整理以下会议记录，提炼结论和待办事项：" },
  { icon: Search, label: "调研与核对", text: "梳理以下主题的关键信息，并标出可核对的来源：" },
  { icon: Code2, label: "分析代码", text: "先了解项目结构，再给出以下改动的实现步骤：" },
];
const fileIdeas = [
  { icon: FileText, label: "提取要点", text: "提炼附件里的关键信息，并标出来源。" },
  { icon: ListChecks, label: "整理清单", text: "从附件整理出行动清单，列明负责人、事项和时间。" },
  { icon: Split, label: "对比差异", text: "逐项对比这些附件，用表格列出一致与差异。" },
];

export function StartOptions({ fileCount, fill }: { fileCount: number; fill: (s: string) => void }) {
  const { token, me } = useAuth();
  const { activeBot, recentChats, lastChat, activeExecutions, unread, decisions } = useWorkspace();
  const bot = activeBot?.id;
  const [browse, show] = useState(false);
  const info = useAsync(
    (signal) => api.get<StartView>("/v1/workspace/start", token!, { bot_id: bot }, signal),
    [token, bot],
  );
  const files = useAsync(
    (signal) =>
      browse
        ? api.get<StartView>("/v1/workspace/start", token!, { bot_id: bot, files: true }, signal)
        : Promise.resolve(null),
    [token, bot, browse],
  );
  const recent = lastChat ?? recentChats.items[0];
  const prompts = fileCount ? fileIdeas.slice(0, fileCount > 1 ? 3 : 2) : ideas;

  const briefing: Array<{ key: string; to: string; title: string; meta: string; tone: "primary" | "warning" | "positive" }> = [];
  if (decisions > 0) {
    briefing.push({
      key: "decisions",
      to: me?.execution_records_enabled ? "/executions?filter=attention" : "/approvals",
      title: `${decisions} 项等待处理`,
      meta: "需要你回答、授权或验收",
      tone: "warning",
    });
  }
  for (const exec of activeExecutions.slice(0, 2)) {
    const waiting = exec.status === "waiting_approval" || exec.pending_approvals > 0;
    briefing.push({
      key: "exec:" + exec.id,
      to: `/conversations/${exec.conversation_id}?turn=${exec.id}`,
      title: exec.goal || "进行中的任务",
      meta: `${exec.bot} · ${waiting ? "等待确认" : "正在执行"}`,
      tone: waiting ? "warning" : "primary",
    });
  }
  for (const item of recentChats.items) {
    if (briefing.length >= 4) break;
    if (!unread.has(item.id) || item.id === recent?.id) continue;
    if (briefing.some((entry) => entry.to.startsWith(`/conversations/${item.id}`))) continue;
    briefing.push({
      key: "unread:" + item.id,
      to: `/conversations/${item.id}`,
      title: item.title || "新对话",
      meta: "有新结果",
      tone: "positive",
    });
  }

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
      <div className="ws-suggestions">
        {prompts.map((item) => (
          <button key={item.label} type="button" onClick={() => fill(item.text)}>
            <item.icon size={16} strokeWidth={1.5} />
            {item.label}
          </button>
        ))}
        {!fileCount && info.data?.can_browse && (
          <button type="button" aria-expanded={browse} onClick={() => show(!browse)}>
            <FolderOpen size={16} strokeWidth={1.5} />
            工作区文件
            <ChevronDown size={16} strokeWidth={1.5} />
          </button>
        )}
      </div>
      {browse && !fileCount && (
        <div className="ws-start-files">
          {files.loading ? (
            <p role="status">正在打开工作区…</p>
          ) : files.error ? (
            <ErrorBanner message={files.error} onRetry={files.reload} />
          ) : files.data?.files.length ? (
            files.data.files.map((name) => (
              <button
                key={name}
                type="button"
                title={name}
                onClick={() => {
                  fill(`@"${name}" `);
                  show(false);
                }}
              >
                <FileText size={16} strokeWidth={1.5} />
                <span>{name}</span>
              </button>
            ))
          ) : (
            <p>工作区暂无文件，可从本机添加</p>
          )}
        </div>
      )}
      {!browse && !fileCount && briefing.length > 0 && (
        <section className="ws-briefing" aria-label="近期动态">
          <div className="ws-briefing-head">
            <span>近期动态</span>
            {me?.execution_records_enabled && (
              <Link to="/executions" className="app-link">
                全部执行记录
              </Link>
            )}
          </div>
          <div className="ws-briefing-grid">
            {briefing.map((entry) => (
              <Link key={entry.key} to={entry.to} className="ws-briefing-card">
                <i className="ws-briefing-dot" data-tone={entry.tone} aria-hidden="true" />
                <div>
                  <strong>{entry.title}</strong>
                  <small>{entry.meta}</small>
                </div>
                <ArrowUpRight size={16} strokeWidth={1.5} className="text-ink-muted shrink-0" />
              </Link>
            ))}
          </div>
        </section>
      )}
      {!browse && !fileCount && recent && !briefing.some((entry) => entry.to.startsWith(`/conversations/${recent.id}`)) && (
        <div className="ws-resume-list">
          <Link to={`/conversations/${recent.id}`}>
            <small>继续上次对话</small>
            <span>{recent.title}</span>
            <ArrowUpRight size={16} strokeWidth={1.5} />
          </Link>
        </div>
      )}
    </>
  );
}
