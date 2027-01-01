import { gsap } from "gsap";
import { easeOut, reducedMotion } from "@/components/motion";
import { avatarGesture } from "./avatarGesture";
import type { ClayShape } from "./clay";

export function animateAvatar(svg: SVGSVGElement) {
  const avatar = svg.parentElement!;
  const target = avatar.closest<HTMLElement>(".ws-clay-grid label, .ws-bot-row, .ws-assistant-row, .ws-bot-pill") ?? avatar;
  const inPicker = target.matches(".ws-clay-grid label");
  let release: (() => void) | undefined;

  function enter(event: PointerEvent) {
    if (event.pointerType === "touch" || release) return;
    const preference = window.matchMedia(reducedMotion);
    if (preference.matches) return;

    const listeners = new AbortController();
    const options = { signal: listeners.signal };
    const eyes = svg.querySelector<SVGGElement>(".ws-avatar-eyes")!;
    const eye = eyes.lastElementChild!;
    const height = Number(eye.getAttribute("height"));
    const top = Number(eye.getAttribute("y"));
    svg.setAttribute("data-looking", "");

    function stop() {
      listeners.abort();
      motion.revert();
      svg.style.removeProperty("transform");
      eyes.style.removeProperty("translate");
      svg.removeAttribute("data-looking");
      release = undefined;
    }

    const motion = gsap.context(() => {
      const gaze = { x: 0, y: 0 };
      const follow = {
        duration: 0.2, ease: easeOut,
        onUpdate: () => { eyes.style.translate = `${gaze.x}px ${gaze.y}px`; },
      };
      const lookX = gsap.quickTo(gaze, "x", follow);
      const lookY = gsap.quickTo(gaze, "y", follow);
      const tilt = gsap.quickTo(svg, "rotation", { ease: easeOut, duration: 0.26 });
      const lift = gsap.to(svg, {
        yPercent: inPicker ? -1.5 : -4, scale: inPicker ? 1.01 : 1.06,
        duration: 0.28, ease: easeOut, onReverseComplete: stop,
      });
      const gesture = avatarGesture(svg, avatar.dataset.shape as ClayShape);
      const wink = gsap.to(eye, {
        attr: { y: top + height * 0.4, height: height * 0.2 },
        delay: 0.06, duration: 0.14, ease: easeOut, repeat: 1, repeatDelay: 0.04, yoyo: true, yoyoEase: true,
      });

      function move(pointer: PointerEvent) {
        const rect = avatar.getBoundingClientRect();
        const dx = pointer.clientX - rect.left - rect.width / 2;
        const dy = pointer.clientY - rect.top - rect.height / 2;
        const radius = Math.max(rect.width / 2, Math.hypot(dx, dy), 1);
        lookX(2.2 * dx / radius);
        lookY(1.6 * dy / radius);
        tilt((inPicker ? 4 : 7) * dx / radius);
      }

      function greet(pointer: PointerEvent) {
        lift.play();
        gesture.timeScale(1);
        if (gesture.progress() === 1) gesture.restart();
        else gesture.play();
        if (!wink.isActive()) wink.restart();
        move(pointer);
      }

      function leave() {
        if (!lift.time()) return stop();
        const returning = gesture.progress() < 0.5;
        const remaining = returning ? gesture.time() : gesture.duration() - gesture.time();
        gesture.timeScale(Math.max(1, remaining / lift.time())).reversed(returning);
        lookX(0);
        lookY(0);
        tilt(0);
        lift.reverse();
      }

      target.addEventListener("pointerenter", greet, options);
      target.addEventListener("pointermove", move, options);
      target.addEventListener("pointerleave", leave, options);
      target.addEventListener("pointercancel", stop, options);
      window.addEventListener("blur", stop, options);
      preference.addEventListener("change", stop, options);
      move(event);
    });
    release = stop;
  }

  target.addEventListener("pointerenter", enter);
  return () => {
    target.removeEventListener("pointerenter", enter);
    release?.();
  };
}
