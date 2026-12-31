import { useLayoutEffect, useRef, useState } from "react";
import { gsap } from "gsap";
import { easeOut, reducedMotion } from "@/components/motion";

export function usePresence(open: boolean, placement: "left" | "right" | "inline") {
  const panel = useRef<HTMLElement>(null);
  const scrim = useRef<HTMLDivElement>(null);
  const [preference] = useState(() => window.matchMedia(reducedMotion));
  const [present, setPresent] = useState(open);
  if (present !== open && (open || preference.matches)) setPresent(open);

  useLayoutEffect(() => {
    const node = panel.current;
    if (!present || !node || preference.matches) return;
    const shade = scrim.current;
    const hidden = placement === "inline"
      ? { x: 24, xPercent: 0, opacity: 0 }
      : { x: 0, xPercent: placement === "left" ? -100 : 100, opacity: 1 };
    const visible = { x: 0, xPercent: 0, opacity: 1, clearProps: "transform,opacity" };

    const motion = gsap.timeline({
      defaults: { ease: easeOut, duration: open ? 0.38 : 0.24 },
      onComplete: () => { if (!open) setPresent(false); },
    });
    if (open && !node.style.transform) {
      gsap.set(node, hidden);
      if (shade) gsap.set(shade, { opacity: 0 });
    }
    motion.to(node, open ? visible : hidden);
    if (shade) {
      const backdrop = open ? { opacity: 1, clearProps: "opacity" } : { opacity: 0 };
      motion.to(shade, { ...backdrop, duration: 0.2 }, 0);
    }

    const finish = () => motion.progress(1);
    preference.addEventListener("change", finish, { once: true });
    return () => {
      preference.removeEventListener("change", finish);
      motion.kill();
    };
  }, [open, placement, preference, present]);

  return { present, panel, scrim };
}
