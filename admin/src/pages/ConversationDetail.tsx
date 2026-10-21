import { useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  ArrowLeft,
  Bot as BotIcon,
  Download,
  Loader2,
  MessagesSquare,
  Send,
  Trash2,
  User,
  Wrench,
} from "lucide-react";
import { useAuth } from "@/auth";
import {
  api,
  downloadFile,
  errorMessage,
  formatDate,
  formatRelative,
} from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  IconButton,
  LoadingRows,
  Spinner,
  Textarea,
  cn,
  useToast,
} from "@/components/ui";
import type {
  Bot,
  Conversation,
  Message,
  MessagesPage,
  Turn,
} from "@/types";

function roleStyle(role: string) {
  switch (role) {
    case "user":
      return {
        label: "用户",
        icon: User,
        tone: "bg-primary-wash text-primary",
        card: "border-[#d7e9fa] bg-[#fbfdff]",
      };
    case "assistant":
      return {
        label: "Assistant",
        icon: BotIcon,
        tone: "bg-[#f5edfd] text-[#5b2c86]",
        card: "border-hairline bg-surface",
      };
    case "tool":
      return {
        label: "Tool",
        icon: Wrench,
        tone: "bg-[#fff1e5] text-[#9a3d00]",
        card: "border-[#f3e3d3] bg-[#fffdf9]",
      };
    default:
      return {
        label: role,
        icon: MessagesSquare,
        tone: "bg-canvas text-ink-muted",
        card: "border-hairline bg-canvas",
      };
  }
}

function MessageCard({ message }: { message: Message }) {
  const style = roleStyle(message.role);
  const hasToolCalls =
    message.tool_calls !== null && message.tool_calls !== undefined;
  const content = message.content || message.draft_content || "";

  return (
    <div className="flex gap-3">
      <div className="hidden w-8 shrink-0 pt-1 sm:block">
        <span
          className={cn(
            "flex h-8 w-8 items-center justify-center rounded-full",
            style.tone,
          )}
        >
          <style.icon size={14} strokeWidth={1.9} />
        </span>
      </div>
      <div className={cn("min-w-0 flex-1 rounded-xl border p-4", style.card)}>
        <div className="mb-2 flex flex-wrap items-center gap-2">
          <span className="text-[12px] font-semibold text-ink">{style.label}</span>
          <span className="text-[10px] text-ink-faint">#{message.seq}</span>
          {message.is_draft ? <Badge tone="orange">草稿</Badge> : null}
          {message.tool_call_id ? (
            <span className="code">call {message.tool_call_id}</span>
          ) : null}
          <span className="ml-auto text-[11px] text-ink-faint">
            {formatDate(message.created_at)}
          </span>
        </div>

        {content ? (
          message.role === "assistant" ? (
            <div className="transcript-md">
              <ReactMarkdown
                remarkPlugins={[remarkGfm]}
                components={{
                  a: ({ node: _node, ...props }) => (
                    <a {...props} target="_blank" rel="noreferrer" />
                  ),
                }}
              >
                {content}
              </ReactMarkdown>
            </div>
          ) : (
            <div className="whitespace-pre-wrap break-words text-[14px] leading-relaxed text-ink-secondary">
              {content}
            </div>
          )
        ) : (
          <div className="text-[13px] italic text-ink-faint">（空消息）</div>
        )}

        {message.attachments?.length ? (
          <div className="mt-3 flex flex-wrap gap-2">
            {message.attachments.map((attachment) => (
              <span
                key={attachment.id}
                className="inline-flex items-center gap-1.5 rounded-md border border-hairline bg-surface px-2 py-1 text-[11px] text-ink-muted"
              >
                <Download size={11} />
                {attachment.name}
              </span>
            ))}
          </div>
        ) : null}

        {hasToolCalls ? (
          <details className="mt-3 rounded-lg border border-hairline bg-surface/80">
            <summary className="cursor-pointer px-3 py-2 text-[12px] font-medium text-ink-muted">
              工具调用参数
            </summary>
            <pre className="max-h-72 overflow-auto border-t border-hairline px-3 py-2 text-[11px] leading-relaxed text-ink-secondary">
              {JSON.stringify(message.tool_calls, null, 2)}
            </pre>
          </details>
        ) : null}
      </div>
    </div>
  );
}

export function ConversationDetailPage() {
  const { id = "" } = useParams();
  const token = useAuth().token!;
  const navigate = useNavigate();
  const toast = useToast();
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const [pendingTurn, setPendingTurn] = useState<Turn | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [olderMessages, setOlderMessages] = useState<Message[]>([]);
  const [olderHasMore, setOlderHasMore] = useState<boolean | null>(null);
  const [loadingEarlier, setLoadingEarlier] = useState(false);
  const transcriptRef = useRef<HTMLDivElement>(null);
  useDocumentTitle("会话详情");

  const conversation = useAsync(
    () => api.get<Conversation>(`/v1/conversations/${id}`, token),
    [token, id],
  );
  const messages = useAsync(
    () =>
      api.get<MessagesPage>(`/v1/conversations/${id}/messages`, token, {
        // before_seq returns the newest window, then older pages can be
        // prepended on demand.
        before_seq: Number.MAX_SAFE_INTEGER,
        limit: 200,
      }),
    [token, id],
  );
  const bots = useAsync(() => api.get<Bot[]>("/v1/bots", token), [token]);

  const allMessages = useMemo(
    () => [...olderMessages, ...(messages.data?.messages ?? [])],
    [olderMessages, messages.data?.messages],
  );
  const hasEarlier = olderHasMore ?? messages.data?.has_more ?? false;

  const botName = useMemo(
    () =>
      (bots.data ?? []).find((bot) => bot.id === conversation.data?.bot_id)?.name ??
      conversation.data?.bot_id?.slice(0, 8) ??
      "Bot",
    [bots.data, conversation.data?.bot_id],
  );

  useEffect(() => {
    // The newest window changed (initial load or a new reply), so drop pages
    // loaded above it to avoid gaps or duplicate sequence numbers.
    setOlderMessages([]);
    setOlderHasMore(null);
  }, [messages.data?.last_seq]);

  useEffect(() => {
    const transcript = transcriptRef.current;
    if (transcript) transcript.scrollTop = transcript.scrollHeight;
  }, [messages.data?.last_seq]);

  async function loadEarlier() {
    const firstSeq = olderMessages[0]?.seq ?? messages.data?.first_seq;
    if (!firstSeq || loadingEarlier) return;
    const transcript = transcriptRef.current;
    const previousHeight = transcript?.scrollHeight ?? 0;
    setLoadingEarlier(true);
    try {
      const page = await api.get<MessagesPage>(
        `/v1/conversations/${id}/messages`,
        token,
        { before_seq: firstSeq, limit: 200 },
      );
      setOlderMessages((current) => [...page.messages, ...current]);
      setOlderHasMore(page.has_more);
      requestAnimationFrame(() => {
        if (transcript) {
          transcript.scrollTop += transcript.scrollHeight - previousHeight;
        }
      });
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setLoadingEarlier(false);
    }
  }

  async function send(event: FormEvent) {
    event.preventDefault();
    const content = text.trim();
    if (!content || sending) return;
    setSending(true);
    try {
      const turn = await api.post<Turn>(
        `/v1/conversations/${id}/turns`,
        token,
        {
          text: content,
          client_msg_id: crypto.randomUUID(),
        },
      );
      setText("");
      setPendingTurn(turn);
      toast.push("消息已发送");
      messages.reload();

      // Poll briefly so the transcript catches up without a manual refresh.
      let current = turn;
      for (let attempt = 0; attempt < 40; attempt += 1) {
        if (
          ["completed", "failed", "cancelled", "interrupted"].includes(
            current.status,
          )
        ) {
          break;
        }
        await new Promise((resolve) => window.setTimeout(resolve, 1500));
        try {
          current = await api.get<Turn>(`/v1/turns/${turn.id}`, token);
          setPendingTurn(current);
          messages.reload();
        } catch {
          break;
        }
      }
      setPendingTurn(null);
      messages.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setSending(false);
    }
  }

  async function remove() {
    setDeleting(true);
    try {
      await api.delete(`/v1/conversations/${id}`, token);
      toast.push("会话已删除");
      navigate("/conversations");
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
      setDeleting(false);
    }
  }

  async function exportAs(format: "markdown" | "json") {
    try {
      await downloadFile(
        `/v1/conversations/${id}/export?format=${format}`,
        token,
        `conversation-${id}.${format === "markdown" ? "md" : "json"}`,
      );
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  if (conversation.loading) {
    return (
      <div className="animate-fade-up">
        <Card>
          <LoadingRows rows={8} columns={2} />
        </Card>
      </div>
    );
  }

  if (conversation.error || !conversation.data) {
    return (
      <div className="animate-fade-up">
        <ErrorBanner
          message={conversation.error ?? "会话不存在"}
          onRetry={conversation.reload}
        />
        <Link to="/conversations" className="app-link mt-4 inline-flex items-center gap-1 text-[13px]">
          <ArrowLeft size={14} /> 返回会话列表
        </Link>
      </div>
    );
  }

  const activeTurn = pendingTurn;
  const isWorking =
    activeTurn && !["completed", "failed", "cancelled", "interrupted"].includes(activeTurn.status);

  return (
    <div className="animate-fade-up">
      <div className="mb-5">
        <Link
          to="/conversations"
          className="mb-3 inline-flex items-center gap-1 text-[12px] text-ink-muted hover:text-ink"
        >
          <ArrowLeft size={13} />
          全部会话
        </Link>
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <h1 className="heading-2 text-balance text-ink">
              {conversation.data.title}
            </h1>
            <div className="mt-2 flex flex-wrap items-center gap-2 text-[12px] text-ink-faint">
              <Badge tone="neutral">
                <BotIcon size={11} />
                {botName}
              </Badge>
              <span>创建于 {formatDate(conversation.data.created_at)}</span>
              <span>·</span>
              <span>更新于 {formatRelative(conversation.data.updated_at)}</span>
              <span>·</span>
              <span>
                {allMessages.length}
                {hasEarlier ? "+" : ""} 条消息
              </span>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            <Button
              variant="utility"
              icon={Download}
              onClick={() => exportAs("markdown")}
            >
              Markdown
            </Button>
            <Button
              variant="utility"
              icon={Download}
              onClick={() => exportAs("json")}
            >
              JSON
            </Button>
            <IconButton
              icon={Trash2}
              label="删除会话"
              onClick={() => setConfirmDelete(true)}
            />
          </div>
        </div>
      </div>

      <Card className="overflow-hidden">
        {messages.error ? (
          <div className="p-4">
            <ErrorBanner message={messages.error} onRetry={messages.reload} />
          </div>
        ) : messages.loading ? (
          <LoadingRows rows={7} columns={2} />
        ) : allMessages.length ? (
          <div ref={transcriptRef} className="max-h-[60vh] overflow-y-auto">
            <div className="space-y-4 p-4 sm:p-5">
              {hasEarlier ? (
                <div className="flex justify-center pb-1">
                  <Button
                    variant="utility"
                    onClick={loadEarlier}
                    loading={loadingEarlier}
                  >
                    加载更早的消息
                  </Button>
                </div>
              ) : null}
              {allMessages.map((message) => (
                <MessageCard key={message.id} message={message} />
              ))}
              {isWorking ? (
                <div className="flex items-center gap-2 rounded-lg border border-[#d7e9fa] bg-[#f5faff] px-3 py-2 text-[12px] text-primary-active">
                  <Loader2 size={14} className="animate-spin" />
                  正在生成回复 · {activeTurn?.status}
                </div>
              ) : null}
            </div>
          </div>
        ) : (
          <EmptyState
            icon={MessagesSquare}
            title="还没有消息"
            description="在下方输入第一条消息，开始这轮对话。"
          />
        )}

        <form
          onSubmit={send}
          className="border-t border-hairline bg-[#fbfaf9] p-3 sm:p-4"
        >
          <Textarea
            value={text}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={(event) => {
              if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
                event.preventDefault();
                void send(event);
              }
            }}
            placeholder="发送一条消息…（⌘/Ctrl + Enter 发送）"
            className="min-h-20 bg-surface"
            disabled={sending}
          />
          <div className="mt-2 flex items-center justify-between gap-3">
            <span className="text-[11px] text-ink-faint">
              消息会作为当前设备发起的一轮对话执行。
            </span>
            <Button
              type="submit"
              variant="primary"
              icon={Send}
              loading={sending}
              disabled={!text.trim()}
            >
              发送
            </Button>
          </div>
        </form>
      </Card>

      <div className="mt-4 flex items-center gap-2 text-[11px] text-ink-faint">
        <Spinner className={messages.loading ? "" : "hidden"} />
        会话 ID：<span className="code">{conversation.data.id}</span>
      </div>

      <ConfirmDialog
        open={confirmDelete}
        onClose={() => setConfirmDelete(false)}
        onConfirm={remove}
        title="删除会话？"
        message="消息、附件关联、事件和心跳都会一并删除，此操作无法撤销。"
        confirmLabel="删除"
        danger
        loading={deleting}
      />
    </div>
  );
}
