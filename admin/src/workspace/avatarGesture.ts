import { gsap } from "gsap";
import { easeOut } from "@/components/motion";
import type { ClayShape } from "./clay";

export function avatarGesture(svg: SVGSVGElement, shape: ClayShape) {
  const timeline = gsap.timeline({ defaults: { ease: easeOut } });
  const part = (name: string) => svg.querySelectorAll(`[data-part="${name}"]`);

  function pulse(name: string, attr: Record<string, string | number>, duration: number, count = 1, start = 0) {
    timeline.to(part(name), { attr, duration, repeat: count * 2 - 1, yoyo: true, yoyoEase: true }, start);
  }

  function bend(name: string, duration: number, ...poses: string[]) {
    const paths = part(name);
    const rest = paths[0].getAttribute("d")!;
    [...poses, rest].forEach((d, i) => {
      timeline.to(paths, { attr: { d }, duration }, i * duration);
    });
  }

  switch (shape) {
    case "pebble":
      pulse("shine", { cx: 25, rx: 5.5, transform: "rotate(24 25 9.2)" }, 0.32);
      break;
    case "cloud":
      pulse("body", { d: "M20 2 C27 2 31 6 31 10 C36 9 39 14 39 20 C39 27 34 30 30 29 C28 35 25 36 20 36 C15 36 12 35 10 29 C6 30 1 27 1 20 C1 14 4 9 9 10 C9 6 13 2 20 2 Z" }, 0.32);
      break;
    case "drop":
      bend("body", 0.2,
        "M12 3 C18 6 36 13 36 24 C36 32 29 37 20 37 C11 37 4 32 4 24 C4 15 14 12 12 3 Z",
        "M26 3 C24 12 36 15 36 24 C36 32 29 37 20 37 C11 37 4 32 4 24 C4 13 20 6 26 3 Z");
      break;
    case "pillow":
      pulse("body", { d: "M20 8 C35 -1 40 7 34 20 C40 33 35 41 20 32 C5 41 0 33 6 20 C0 7 5 -1 20 8 Z" }, 0.26);
      break;
    case "mochi":
      pulse("body", { d: "M20 8 C30 8 39 20 39 27 C39 35 30 36 20 36 C10 36 1 35 1 27 C1 20 10 8 20 8 Z" }, 0.28);
      pulse("blush", { rx: 4.6, ry: 2.6 }, 0.26, 1, 0.06);
      break;
    case "dome":
      timeline.to(part("wave"), { attr: { opacity: 1 }, duration: 0.14 }, 0)
        .to(part("wave"), { attr: { transform: "translate(0 -21)" }, duration: 0.55, ease: "sine.inOut" }, 0)
        .to(part("wave"), { attr: { opacity: 0 }, duration: 0.18 }, 0.37);
      break;
    case "heart":
      pulse("body", { d: "M20 38 C16 38 1 25 1 13 C1 1 14 -1 20 7 C26 -1 39 1 39 13 C39 25 24 38 20 38Z" }, 0.17, 2);
      break;
    case "star":
      pulse("body", { transform: "rotate(32 20 20)" }, 0.29);
      pulse("shine", { rx: 12, ry: 5.5 }, 0.18);
      break;
    case "flower":
      pulse("body", { transform: "rotate(-22 20 20)" }, 0.32);
      pulse("center", { r: 7.5 }, 0.27);
      break;
    case "flame":
      bend("body", 0.15,
        "M13 2 C23 4 29 10 27 18 Q35 13 33 8 C45 26 32 38 20 38 C6 38 1 24 6 16 L10 20 C9 12 18 10 13 2Z",
        "M28 2 C26 8 34 11 31 16 Q36 15 36 13 C43 27 32 38 20 38 C6 38 -1 22 9 9 L11 16 C14 6 20 10 28 2Z",
        "M18 2 C27 6 28 11 29 17 Q35 13 33 9 C44 27 32 38 20 38 C6 38 1 25 6 14 L10 18 C9 10 21 10 18 2Z");
      break;
    case "cat":
      pulse("whiskers", { d: "M3 20L10 24M3 30L10 26M37 20L30 24M37 30L30 26" }, 0.16, 2);
      pulse("smile", { d: "M15 26Q18 31 20 25Q22 31 25 26" }, 0.28);
      break;
    case "rabbit":
      bend("body", 0.2,
        "M9 17 C-7 10 4 -3 17 14 L23 14 C21 -3 37 -4 31 17 C42 27 33 38 20 38 C7 38 -2 27 9 17Z",
        "M9 17 C3 -4 19 -3 17 14 L23 14 C36 -3 47 10 31 17 C42 27 33 38 20 38 C7 38 -2 27 9 17Z");
      bend("ears", 0.2, "M6 9L13 15M28 5L27 14", "M12 5L13 14M34 9L27 15");
      break;
    case "bear":
      pulse("muzzle", { cy: 26, rx: 8.6, ry: 6.3 }, 0.17, 2);
      pulse("nose", { cy: 23.8, rx: 4.1, ry: 2.7 }, 0.17, 2);
      break;
    case "frog":
      pulse("smile", { d: "M8 21Q20 40 32 21" }, 0.32);
      break;
    case "fox":
      pulse("body", { d: "M5 18 Q-1 12 1 8 Q4 3 15 10 Q20 8 25 10 Q36 3 39 8 Q41 12 35 18 L39 21 Q38 29 23 37 Q20 39 17 37 Q2 29 1 21Z" }, 0.25);
      pulse("mask", { d: "M4 9L8 16L13 12M36 9L32 16L27 12M2 20Q14 19 20 30Q26 19 38 20L20 39Z" }, 0.25);
      break;
    case "owl":
      pulse("left-disc", { r: 9.4 }, 0.21);
      pulse("right-disc", { r: 9.4 }, 0.21, 1, 0.19);
      break;
    case "penguin":
      pulse("body", { d: "M6 19 C7 -2 33 -2 34 19 Q41 9 39 19 L33 29 C29 40 11 40 7 29 L3 30 Q-1 28 6 19Z" }, 0.19, 2);
      break;
    case "octopus":
      bend("body", 0.21,
        "M4 22 C1 -4 39 -4 36 22 C35 27 41 27 38 34 Q35 38 30 30 Q27 38 20 33 Q13 42 10 30 Q5 34 1 28 C-1 22 5 27 4 22Z",
        "M4 22 C1 -4 39 -4 36 22 C35 27 41 22 39 28 Q35 34 30 30 Q27 42 20 33 Q13 38 10 30 Q5 38 2 34 C-1 27 5 27 4 22Z");
      pulse("mouth", { r: 4 }, 0.27);
      break;
    case "sprout":
      bend("body", 0.23,
        "M18 12 Q4 15 2 7 Q11 1 17 9 Q14 1 28 1 Q28 10 22 12 L22 14 C41 13 42 38 20 38 C-2 38 -1 13 18 14Z",
        "M18 12 Q12 10 12 1 Q26 1 23 9 Q29 1 38 7 Q36 15 22 12 L22 14 C41 13 42 38 20 38 C-2 38 -1 13 18 14Z");
      break;
    case "planet":
      timeline.to(part("ring"), { attr: { transform: "rotate(360 20 20)" }, duration: 0.86, ease: "sine.inOut" });
      break;
  }
  return timeline;
}
