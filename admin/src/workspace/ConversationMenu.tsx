import { useRef, useState, type ReactNode } from "react";
import { ChevronDown, FileJson, FileText, PencilLine, Pin, PinOff, Download, Trash2 } from "lucide-react";
import { api, downloadFile, errorMessage } from "@/api";
import { Button, Field, Input, Modal, useToast } from "@/components/ui";
import { invalidate } from "@/hooks";
import type { Conversation } from "@/types";
import { dismissMenu, useMenu } from "./dismissMenu";

type Format = "markdown" | "json";

export function ConversationMenu({ conversation, token, onUpdate, onDelete, children }: {
  conversation: Conversation | null;
  token: string;
  onUpdate: (data: Conversation) => void;
  onDelete: () => void;
  children: ReactNode;
}) {
  const menu = useMenu();
  const toast = useToast();
  const input = useRef<HTMLInputElement>(null);
  const [dialog, setDialog] = useState<"rename" | "export" | null>(null);
  const [name, setName] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState<"rename" | "pin" | Format | null>(null);
  const pinned = !!conversation?.pinned_at;
  const PinIcon = pinned ? PinOff : Pin;

  function close() {
    if (busy) return;
    setError("");
    setDialog(null);
  }

  async function update(change: { title: string } | { pinned: boolean }) {
    if (!conversation || busy) return;
    const pin = "pinned" in change;
    setBusy(pin ? "pin" : "rename");
    setError("");
    try {
      const saved = await api.patch<Omit<Conversation, "branch">>(`/v1/conversations/${conversation.id}`, token, change);
      onUpdate({ ...conversation, ...saved });
      invalidate("conversations");
      setDialog(null);
      if (pin) toast.push(saved.pinned_at ? "已置顶对话" : "已取消置顶");
    } catch (caught) {
      if (pin) toast.push(errorMessage(caught), "error");
      else {
        setError(errorMessage(caught));
        input.current?.focus();
      }
    } finally {
      setBusy(null);
    }
  }

  function rename() {
    const title = name.trim();
    if (!title || Array.from(title).length > 200) {
      setError(title ? "对话标题最多 200 个字符" : "请输入对话标题");
      input.current?.focus();
      return;
    }
    if (title === conversation?.title) close();
    else void update({ title });
  }

  async function exportAs(format: Format) {
    if (!conversation || busy) return;
    setBusy(format);
    setError("");
    try {
      const id = conversation.id;
      await downloadFile(`/v1/conversations/${id}/export?format=${format}`, token, `conversation-${id}.${format === "markdown" ? "md" : "json"}`);
      setDialog(null);
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(null);
    }
  }

  return <div className="ws-chat-context">
    <details ref={menu} className="ws-chat-menu" onKeyDown={dismissMenu}>
      <summary aria-label="对话选项" aria-describedby="active-conversation" title={conversation?.title}>
        <h1 id="active-conversation">{conversation?.title || "正在读取对话…"}</h1>
        <ChevronDown size={16} strokeWidth={1.5} />
      </summary>
      <div onClick={event => {
        if (!(event.target as Element).closest("button, a") || !menu.current) return;
        if (menu.current.contains(document.activeElement)) menu.current.querySelector("summary")?.focus({ preventScroll: true });
        menu.current.removeAttribute("open");
      }}>
        {children}
        <button type="button" disabled={!conversation || !!busy} onClick={() => {
          setName(conversation?.title ?? "");
          setDialog("rename");
        }}><PencilLine size={16} strokeWidth={1.5} />重命名</button>
        {conversation && "pinned_at" in conversation && <button type="button" disabled={!!busy} aria-busy={busy === "pin"}
          onClick={() => void update({ pinned: !pinned })}>
          <PinIcon size={16} strokeWidth={1.5} />{pinned ? "取消置顶" : "置顶对话"}
        </button>}
        <button type="button" disabled={!conversation || !!busy} onClick={() => setDialog("export")}>
          <Download size={16} strokeWidth={1.5} />导出对话
        </button>
        <button type="button" disabled={!conversation || !!busy} onClick={onDelete}>
          <Trash2 size={16} strokeWidth={1.5} />删除对话
        </button>
      </div>
    </details>
    <Modal open={dialog === "rename"} title="重命名对话" onClose={close} width="max-w-sm" footer={<>
      <Button type="button" variant="secondary" disabled={!!busy} onClick={close}>取消</Button>
      <Button type="button" variant="primary" loading={busy === "rename"} onClick={rename}>保存</Button>
    </>}>
      <Field label="对话标题" error={error}>
        <Input ref={input} data-autofocus value={name} readOnly={!!busy}
          onFocus={event => event.currentTarget.select()}
          onChange={event => { setName(event.target.value); setError(""); }}
          onKeyDown={event => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
            event.preventDefault();
            if (!event.repeat) rename();
          }} />
      </Field>
    </Modal>
    <Modal open={dialog === "export"} title="导出对话" onClose={close} width="max-w-sm">
      <div className="grid gap-2">
        <Button data-autofocus type="button" icon={FileText} loading={busy === "markdown"} disabled={!!busy}
          onClick={() => void exportAs("markdown")}>Markdown 文档 (.md)</Button>
        <Button type="button" icon={FileJson} loading={busy === "json"} disabled={!!busy}
          onClick={() => void exportAs("json")}>JSON 数据 (.json)</Button>
        {error && <p role="alert" className="text-meta text-danger">{error}</p>}
      </div>
    </Modal>
  </div>;
}
