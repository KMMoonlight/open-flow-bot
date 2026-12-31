import { useEffect, useRef, type RefObject } from "react";

const dialogs = new Set<RefObject<HTMLElement | null>>();
let bodyOverflow = "";

export function useDialog(
  open: boolean,
  container: RefObject<HTMLElement | null>,
  onClose: () => void,
) {
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });

  useEffect(() => {
    if (!open) return;
    const previousFocus = document.activeElement as HTMLElement | null;
    if (!dialogs.size) bodyOverflow = document.body.style.overflow;
    dialogs.add(container);
    const topmost = () => Array.from(dialogs).at(-1) === container;
    document.body.style.overflow = "hidden";
    const focusable = () =>
      Array.from(container.current?.querySelectorAll<HTMLElement>(
        'button:not(:disabled), a[href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), summary, [tabindex="0"]',
      ) ?? []).filter((element) => element.getClientRects().length > 0);
    const frame = requestAnimationFrame(() => {
      if (!topmost() || container.current?.contains(document.activeElement)) return;
      const target = container.current?.querySelector<HTMLElement>("[data-autofocus], [autofocus]") ?? focusable()[0];
      target?.focus();
    });
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || !topmost()) return;
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        close.current();
      }
      if (event.key !== "Tab") return;
      const elements = focusable();
      const first = elements[0];
      const last = elements[elements.length - 1];
      if (!first) {
        event.preventDefault();
        return;
      }
      if (event.shiftKey && (document.activeElement === first || !container.current?.contains(document.activeElement))) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (document.activeElement === last || !container.current?.contains(document.activeElement))) {
        event.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener("keydown", onKey);
      const restore = topmost();
      dialogs.delete(container);
      if (!dialogs.size) document.body.style.overflow = bodyOverflow;
      if (restore && previousFocus?.isConnected) previousFocus.focus({ preventScroll: true });
    };
  }, [open, container]);
}
