import { tr } from "@/i18n";
import { createContext, useCallback, useContext, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";
import { ResizableDock } from "@/components/primitives";
import { useDialog } from "@/components/useDialog";
import { usePresence } from "./usePresence";

type Selection = { list: string; key: string; trigger: HTMLButtonElement; root: HTMLElement };

export function useFilePanel() {
  const [selection, setSelection] = useState<Selection | null>(null);
  const dismiss = useCallback((list?: string) => {
    setSelection(current => !list || current?.list === list ? null : current);
  }, []);
  return { selection, setSelection, dismiss };
}

export const FilePanel = createContext<ReturnType<typeof useFilePanel> | null>(null);

export function useFileList() {
  const list = useId();
  const { selection, setSelection, dismiss } = useContext(FilePanel)!;
  const current = selection?.list === list ? selection : null;
  useLayoutEffect(() => () => dismiss(list), [dismiss, list]);
  function open(key: string, trigger: HTMLButtonElement) {
    const root = trigger.closest<HTMLElement>(".ws-app");
    if (root) setSelection({ list, key, trigger, root });
  }
  function close() {
    dismiss(list);
    current?.trigger.focus({ preventScroll: true });
  }
  function drawer(content: ReactNode) {
    return current && createPortal(
      <ResizableDock storageKey="wency.fileWidth" className="ws-file-dock" label={tr("调整文件预览宽度")}
        defaultWidth={520} minWidth={380} maxWidth={1080}>
        {controls => <FileDrawer {...controls} selection={current} close={close}>{content}</FileDrawer>}
      </ResizableDock>, current.root);
  }
  return { current, open, close, drawer };
}

function FileDrawer({ selection, expanded, toggleExpand, expandButton, children, close }: {
  selection: Selection; expanded: boolean; toggleExpand: () => void; expandButton: ReactNode;
  children: ReactNode; close: () => void;
}) {
  const { panel } = usePresence(true, "inline");
  const closeButton = useRef<HTMLButtonElement>(null);
  useDialog(expanded, panel, toggleExpand);
  useLayoutEffect(() => {
    closeButton.current?.focus({ preventScroll: true });
    selection.trigger.scrollIntoView({ block: "nearest" });
  }, [selection]);
  useEffect(() => {
    if (expanded) return;
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
      if (document.querySelector('[aria-modal="true"]')) return;
      event.preventDefault();
      close();
    };
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, [expanded, close]);
  return <aside id="reply-file-drawer" ref={panel} aria-label={tr("文件预览")} className="ws-file-drawer"
    role={expanded ? "dialog" : "complementary"} aria-modal={expanded || undefined}>
    <div className="ws-file-window">
      {expandButton}
      <button type="button" className="ws-icon" aria-label={tr("关闭文件预览")} title={tr("关闭文件预览")}
        ref={closeButton} onClick={close}><X size={16} strokeWidth={1.5} /></button>
    </div>
    {children}
  </aside>;
}
