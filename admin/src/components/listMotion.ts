import { reducedMotion } from "./motion";

export function animateList(list: HTMLElement | null) {
  if (!list || !list.animate) return;
  const preference = window.matchMedia(reducedMotion);
  const easing = getComputedStyle(document.documentElement).getPropertyValue("--ease-out").trim();
  const playing = new Map<HTMLElement, Animation>();
  let positions = new Map<HTMLElement, { x: number; y: number }>();

  function stop() {
    playing.forEach(animation => animation.cancel());
    playing.clear();
  }

  function measure(animate: boolean) {
    if (!list || preference.matches) return;
    const origin = list.getBoundingClientRect();
    const next = new Map<HTMLElement, { x: number; y: number }>();
    const changes = [];
    for (const item of list.children) {
      if (!(item instanceof HTMLElement)) continue;
      const rect = item.getBoundingClientRect();
      const [dx = 0, dy = 0] = playing.has(item)
        ? getComputedStyle(item).translate.split(" ").map(parseFloat)
        : [];
      const x = rect.left - origin.left + list.scrollLeft - (dx || 0);
      const y = rect.top - origin.top + list.scrollTop - (dy || 0);
      next.set(item, { x, y });
      if (!animate || !rect.height || rect.bottom < 0 || rect.top > innerHeight) continue;
      const before = positions.get(item);
      if (!before) {
        changes.push({ item, from: { opacity: 0, translate: "0 12px" } });
      } else {
        const left = before.x + (dx || 0) - x;
        const top = before.y + (dy || 0) - y;
        if (Math.abs(left) + Math.abs(top) > 1) {
          changes.push({ item, from: { translate: left + "px " + top + "px" } });
        }
      }
    }
    positions = next;
    if (!animate) return;
    stop();
    let delay = 0;
    for (const { item, from } of changes) {
      const added = "opacity" in from;
      const animation = item.animate([from, { translate: "0 0", ...(added && { opacity: 1 }) }], {
        easing, duration: added ? 300 : 380, fill: "backwards", delay: added ? delay : 0,
      });
      if (added) delay = Math.min(delay + 35, 140);
      animation.id = added ? "list-add" : "list-move";
      playing.set(item, animation);
      animation.onfinish = () => playing.delete(item);
    }
  }

  const reset = () => {
    stop();
    positions.clear();
    measure(false);
  };
  const observer = new MutationObserver(() => measure(true));
  observer.observe(list, { childList: true });
  const resize = new ResizeObserver(() => measure(false));
  resize.observe(list);
  preference.addEventListener("change", reset);
  measure(true);
  return () => {
    preference.removeEventListener("change", reset);
    observer.disconnect();
    resize.disconnect();
    stop();
  };
}
