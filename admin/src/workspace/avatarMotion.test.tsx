import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { flushSync } from "react-dom";
import { createRoot, type Root } from "react-dom/client";
import { gsap } from "gsap";
import { BotAvatar } from "./BotAvatar";
import { shapeIds } from "./clay";

const host = document.createElement("div");
let root: Root;
let preference: EventTarget & { matches: boolean };

beforeEach(() => {
  preference = Object.assign(new EventTarget(), { matches: false });
  vi.stubGlobal("matchMedia", () => preference);
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  root.unmount();
  host.remove();
  vi.unstubAllGlobals();
});

function renderAvatar(value = "clay:cloud") {
  flushSync(() => root.render(
    <div className="ws-clay-grid">
      <label><input type="radio" /><BotAvatar bot={{ avatar: value }} status="running" /></label>
    </div>,
  ));
  const target = host.querySelector("label")!;
  const svg = host.querySelector("svg")!;
  const eye = svg.querySelector(".ws-avatar-eyes rect:last-child")!;
  const point = (type: string, pointerType = "mouse") =>
    target.dispatchEvent(new PointerEvent(type, { pointerType, clientX: 30, clientY: 10 }));
  return { point, svg, eye };
}

it.each(shapeIds)("%s 悬停时有独立动作，取消后恢复原图", shape => {
  const { point, svg } = renderAvatar(`clay:${shape}:6`);
  const parts = [...svg.querySelectorAll("[data-part]")];
  const drawing = () => parts.map(part => part.outerHTML);
  const initial = drawing();
  point("pointerenter");
  const gesture = gsap.getTweensOf(parts)[0].parent!;
  gesture.time(0.16);
  expect(drawing()).not.toEqual(initial);
  expect(drawing().join("")).not.toMatch(/NaN|undefined/);
  const [mask, body] = svg.querySelectorAll('[data-part="body"]');
  expect(body.getAttribute("d")).toBe(mask.getAttribute("d"));
  expect(body.getAttribute("transform")).toBe(mask.getAttribute("transform"));
  point("pointercancel");
  expect(drawing()).toEqual(initial);
  expect(gsap.getTweensOf(parts)).toHaveLength(0);
});

it("兔子两耳交替摆动，耳内高光同步移动", () => {
  const { point, svg } = renderAvatar("clay:rabbit:5");
  const ears = svg.querySelector('[data-part="ears"]')!;
  const body = svg.querySelector('[data-part="body"]')!;
  const pose = () => [body.getAttribute("d"), ears.getAttribute("d")];
  const rest = pose();
  point("pointerenter");
  const gesture = gsap.getTweensOf(ears)[0].parent!;
  gesture.progress(1 / 3);
  const left = pose();
  gesture.progress(2 / 3);
  const right = pose();
  for (const index of [0, 1]) {
    expect(new Set([rest[index], left[index], right[index]]).size).toBe(3);
  }
  gesture.progress(1);
  expect(pose()).toEqual(rest);
});

it("星环绕行星转一圈，球体和面部不跟着转", () => {
  const { point, svg } = renderAvatar("clay:planet:8");
  const ring = svg.querySelector('[data-part="ring"]')!;
  point("pointerenter");
  const gesture = gsap.getTweensOf(ring)[0].parent!;
  gesture.progress(0.5);
  expect(ring.getAttribute("transform")).toBe("rotate(180 20 20)");
  expect(svg.querySelector('[data-part="body"]')!.hasAttribute("transform")).toBe(false);
  expect(svg.querySelector(".ws-avatar-eyes")!.hasAttribute("transform")).toBe(false);
  gesture.progress(1);
  expect(ring.getAttribute("transform")).toBe("rotate(360 20 20)");
});

it("从选项进入时只眨眼一次，切换到减少动态效果后立即复位", () => {
  const { point, svg, eye } = renderAvatar();
  const initial = eye.outerHTML;
  point("pointerenter");
  const [wink] = gsap.getTweensOf(eye);
  wink.totalProgress(0.5);
  expect(Number(eye.getAttribute("height"))).toBeLessThan(3);
  point("pointermove");
  expect(gsap.getTweensOf(eye)).toEqual([wink]);
  expect(host.querySelector("input")!.checked).toBe(false);
  expect(host.querySelector(".ws-avatar-status")!.getAttribute("style")).toBeNull();
  preference.matches = true;
  preference.dispatchEvent(new Event("change"));
  expect(eye.outerHTML).toBe(initial);
  expect(svg.style.transform).toBe("");
  point("pointerleave");
  point("pointerenter");
  expect(svg.hasAttribute("data-looking")).toBe(false);
  expect(gsap.getTweensOf([svg, eye])).toHaveLength(0);
});

it("快速划过、取消指针和更换形状时清理动画，触控不触发悬停", () => {
  const { point, svg, eye } = renderAvatar("clay:cat:6");
  point("pointerenter", "touch");
  expect(svg.hasAttribute("data-looking")).toBe(false);
  for (const exit of ["pointerleave", "pointercancel"]) {
    point("pointerenter");
    expect(svg.hasAttribute("data-looking")).toBe(true);
    point(exit);
    expect(svg.hasAttribute("data-looking")).toBe(false);
  }
  point("pointerenter");
  gsap.getTweensOf(eye)[0].totalProgress(0.5);
  renderAvatar("clay:rabbit:6");
  expect(eye.getAttribute("height")).toBe("7");
  expect(gsap.getTweensOf([svg, eye])).toHaveLength(0);
  expect(svg.hasAttribute("data-looking")).toBe(false);
});

it("回正途中再次移入可以继续跟随，最终离开后清除临时位移", () => {
  const { point, svg, eye } = renderAvatar();
  point("pointerenter");
  const lift = gsap.getTweensOf(svg).find(tween => tween.vars.yPercent)!;
  lift.progress(0.9);
  point("pointerleave");
  lift.progress(0.4);
  const pose = () => ["x", "y", "yPercent", "scaleX", "scaleY", "rotation"].map(key => gsap.getProperty(svg, key));
  const position = pose();
  expect(gsap.getProperty(svg, "yPercent")).toBeLessThan(0);
  point("pointerenter");
  expect(pose()).toEqual(position);
  expect(lift.reversed()).toBe(false);
  point("pointerleave");
  lift.progress(0);
  expect(svg.style.transform).toBe("");
  expect(eye.parentElement!.style.translate).toBe("");
  expect(svg.hasAttribute("data-looking")).toBe(false);
  expect(gsap.getTweensOf([svg, eye])).toHaveLength(0);
});
