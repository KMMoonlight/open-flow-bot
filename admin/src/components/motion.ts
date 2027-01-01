import { useLayoutEffect, useRef } from "react";
import { useLocation } from "react-router-dom";
import { gsap } from "gsap";
import { CustomEase } from "gsap/CustomEase";

gsap.registerPlugin(CustomEase);

export const easeOut = CustomEase.create("wency", "0.22,1,0.36,1");
export const reducedMotion = "(prefers-reduced-motion: reduce)";

function entrance(compose: (timeline: gsap.core.Timeline, root: HTMLElement) => void, cleanup?: () => void) {
  return (root: HTMLElement | null) => {
    if (!root) return;
    const preference = window.matchMedia(reducedMotion);
    if (preference.matches) return;

    const timeline = gsap.timeline({ defaults: { ease: easeOut, duration: 0.34 } });
    let active = true;
    const finish = () => {
      if (!active) return;
      active = false;
      preference.removeEventListener("change", finish);
      timeline.revert();
      cleanup?.();
    };
    preference.addEventListener("change", finish);
    timeline.eventCallback("onComplete", finish);
    compose(timeline, root);
    if (!timeline.duration()) finish();
    return finish;
  };
}

export const enterLogin = entrance((timeline, root) => {
  timeline.from(root.children, { opacity: 0, y: 22, duration: 0.46, stagger: 0.075 });
});

const revealNavigation = entrance((timeline, root) => {
  timeline.from(root.querySelectorAll(":scope > :not(.nav-selection)"), { opacity: 0, x: -18, stagger: { amount: 0.12 }, duration: 0.4 });
});

export function enterNavigation(root: HTMLElement | null) {
  if (!root) return;
  const finish = revealNavigation(root);
  const stop = followSelection(root, '.ws-hub-link.is-active, .ws-bot-row.is-active, .ws-channel-row.is-active, .admin-nav-item[aria-current="page"]');
  return () => {
    stop?.();
    finish?.();
  };
}

export function followSelection(root: HTMLElement | null, selector: string) {
  const marker = root?.querySelector<HTMLElement>(":scope > .nav-selection");
  if (!root || !marker) return;
  const selected = () => root.querySelector<HTMLElement>(selector);
  let current = selected();
  let stop: (() => void) | undefined;
  const observer = new MutationObserver(() => {
    const next = selected();
    if (next === current) return;
    const previous = current;
    current = next;
    const start = (marker.hasAttribute("data-moving") ? marker : previous)?.getBoundingClientRect();
    stop?.();
    if (!next || !previous?.isConnected || start === undefined || window.matchMedia(reducedMotion).matches) return;
    const target = next.getBoundingClientRect();
    const x = start.left - target.left;
    const y = start.top - target.top;
    if (!target.width || Math.abs(x) + Math.abs(y) < 1 || next.getAnimations?.().some(a => a.id === "list-move")) return;
    const origin = root.getBoundingClientRect();
    Object.assign(marker.style, {
      top: target.top - origin.top - root.clientTop + root.scrollTop + "px",
      left: target.left - origin.left - root.clientLeft + root.scrollLeft + "px",
      width: target.width + "px", height: target.height + "px",
    });
    marker.setAttribute("data-moving", "");
    stop = entrance(timeline => {
      timeline.from(marker, { x, y, scaleX: start.width / target.width, duration: 0.38 });
    }, () => {
      marker.removeAttribute("data-moving");
      marker.removeAttribute("style");
    })(marker);
  });
  const onScroll = () => stop?.();
  root.addEventListener("scroll", onScroll, true);
  observer.observe(root, { subtree: true, attributeFilter: ["aria-current", "aria-pressed"], childList: true });
  return () => {
    root.removeEventListener("scroll", onScroll, true);
    observer.disconnect();
    stop?.();
  };
}

const enterPage = entrance((timeline, root) => {
  const page = (root.querySelector(".ws-settings-panel") ?? root).firstElementChild;
  if (!page || page.matches(".ws-home")) return;
  const chat = root.querySelector(".ws-chat-scroll");
  if (chat) {
    timeline.from(chat, { opacity: 0.1, x: 20, duration: 0.4 });
    const dock = root.querySelector(".ws-composer-dock");
    if (dock) timeline.from(dock, { opacity: 0.25 }, 0.06);
    return;
  }
  const sections = Array.from(page.children).filter(node =>
    node instanceof HTMLElement && !node.hidden && !node.matches("input, script, style, [role=dialog]"),
  ).slice(0, 6);
  timeline.from(sections.length ? sections : page, {
    opacity: 0.08, y: 18, duration: 0.4, stagger: { each: 0.045 },
  });
});

export function usePageMotion<T extends HTMLElement>() {
  const { pathname } = useLocation();
  const page = useRef<T>(null);
  useLayoutEffect(() => enterPage(page.current), [pathname]);
  return page;
}

const enterIdentity = entrance((timeline, root) => {
  const avatar = root.querySelector(".ws-avatar");
  if (avatar) timeline.from(avatar, { scale: 0.78, opacity: 0, duration: 0.38 });
  timeline.from(root.querySelector(".ws-bot-pill-name, h2"), { x: 10, opacity: 0 }, 0.04);
});

export function useIdentityMotion<T extends HTMLElement>(id: string | undefined) {
  const identity = useRef<T>(null);
  useLayoutEffect(() => id ? enterIdentity(identity.current) : undefined, [id]);
  return identity;
}

export function usePanelShift(visible: boolean) {
  const content = useRef<HTMLElement>(null);
  const width = useRef(0);
  useLayoutEffect(() => {
    const root = content.current;
    if (!root) return;
    const next = visible ? root.nextElementSibling?.clientWidth ?? 0 : 0;
    const distance = (next - width.current) / 2;
    width.current = next;
    if (!distance || !root.querySelector(".ws-main-chat")) return;
    return entrance(timeline => {
      timeline.from(root, { x: distance, duration: 0.4 });
    })(root);
  }, [visible]);
  return content;
}

export const enterWelcome = entrance((timeline, root) => {
  timeline.from(root.querySelector(".ws-home-scroll"), { y: 20, duration: 0.48 })
    .from(root.querySelector(".ws-welcome .ws-avatar"), { opacity: 0, scale: 0.78, duration: 0.46 }, 0)
    .from(root.querySelectorAll(".ws-welcome h1, .ws-welcome p"), { opacity: 0, y: 10, stagger: 0.055 }, 0.07)
    .from(root.querySelector(".ws-composer-dock"), { opacity: 0.12, y: 22, duration: 0.44 }, 0.13);
});

const revealDialog = entrance((timeline, root) => {
  timeline.from(root.firstElementChild, { opacity: 0, duration: 0.24 })
    .from(root.lastElementChild, { opacity: 0, scale: 0.955, y: 22, duration: 0.38 }, 0);
});

let stopExit: (() => void) | undefined;

export function enterDialog(root: HTMLElement | null) {
  if (!root) return;
  stopExit?.();
  const finish = revealDialog(root);
  return () => {
    const panel = root.lastElementChild as HTMLElement;
    const rect = panel.getBoundingClientRect();
    const opacity = Number(panel.style.opacity || 1);
    finish?.();
    if (!rect.width || window.matchMedia(reducedMotion).matches) return;
    const layer = document.createElement("div");
    layer.inert = true;
    layer.setAttribute("aria-hidden", "true");
    layer.className = "dialog-exit fixed inset-0 z-50 pointer-events-none bg-scrim backdrop-blur-[2px]";
    const surface = document.createElement("div");
    surface.className = "absolute rounded-xl border border-hairline bg-surface shadow-elevated";
    Object.assign(surface.style, {
      top: rect.top + "px", left: rect.left + "px", width: rect.width + "px", height: rect.height + "px",
    });
    layer.append(surface);
    root.after(layer);
    stopExit?.();
    stopExit = entrance(timeline => {
      timeline.fromTo(layer, { opacity }, { opacity: 0, duration: 0.2 })
        .fromTo(surface, { opacity: 0.72 }, { y: 14, scale: 0.96, opacity: 0, duration: 0.18 }, 0);
    }, () => {
      layer.remove();
      stopExit = undefined;
    })(layer);
  };
}

export const enterItem = entrance((timeline, root) => {
  timeline.from(root, { opacity: 0, y: 14, duration: 0.32 });
});

export const enterMessage = entrance((timeline, root) => {
  const user = root.classList.contains("ws-message-user");
  const avatar = root.querySelector(".ws-avatar");
  if (avatar) timeline.from(avatar, { opacity: 0, scale: 0.8 });
  timeline.from(root.querySelector(".ws-message-content"), {
    opacity: 0, x: user ? 10 : -8, y: user ? 16 : 12, scale: user ? 0.96 : 1,
    transformOrigin: user ? "right bottom" : "left top", duration: 0.38,
  }, user ? 0 : 0.045);
});

export const enterTools = entrance((timeline, root) => {
  timeline.from(root.querySelectorAll("button"), { opacity: 0, y: 10, duration: 0.24, stagger: 0.035 });
});

export const enterMenu = entrance((timeline, root) => {
  timeline.from(root, { opacity: 0, duration: 0.22 })
    .from(root.children, { opacity: 0.15, y: 9, duration: 0.28, stagger: { amount: 0.065 } }, 0);
});
