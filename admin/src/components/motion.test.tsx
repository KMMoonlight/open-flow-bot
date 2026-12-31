import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { flushSync } from "react-dom";
import { createRoot, type Root } from "react-dom/client";
import { gsap } from "gsap";
import { enterDialog, enterItem, enterMessage, enterNavigation } from "./motion";
import { usePresence } from "@/workspace/usePresence";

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

function Panel({ open }: { open: boolean }) {
  const { present, panel } = usePresence(open, "inline");
  return present ? <aside ref={panel} /> : null;
}

function animation(node: Element) {
  const tweens = gsap.getTweensOf(node);
  expect(tweens).toHaveLength(1);
  return tweens[0].parent!;
}

it("流式追加内容时沿用同一次入场，结束时清理样式", () => {
  const update = (text: string) => flushSync(() => root.render(
    <article ref={enterMessage}><div className="ws-message-content">{text}</div></article>,
  ));
  update("收到");
  const message = host.querySelector<HTMLElement>(".ws-message-content")!;
  const entry = animation(message);
  entry.progress(0.4);
  update("收到你的消息");
  expect(animation(message)).toBe(entry);
  entry.progress(1);
  update("收到你的消息。");
  expect(gsap.getTweensOf(message)).toHaveLength(0);
  expect(message.style.opacity).toBe("");
  expect(message.style.transform).toBe("");
});

it("面板关闭中再次打开时衔接当前位置，旧动画不会移除面板", () => {
  const toggle = (open: boolean) => flushSync(() => root.render(<Panel open={open} />));
  toggle(true);
  const panel = host.querySelector("aside")!;
  animation(panel).progress(1);
  toggle(false);
  animation(panel).progress(0.25);
  const opacity = panel.style.opacity;
  expect(Number(opacity)).toBeGreaterThan(0);
  expect(Number(opacity)).toBeLessThan(1);
  toggle(true);
  expect(panel.style.opacity).toBe(opacity);
  animation(panel).progress(1);
  expect(host.querySelector("aside")).toBe(panel);
  expect(panel.style.transform).toBe("");
  toggle(false);
  flushSync(() => {
    preference.matches = true;
    preference.dispatchEvent(new Event("change"));
  });
  expect(host.childElementCount).toBe(0);
});

it("启用减少动态效果时立即结束入场，后续打开和关闭直接生效", () => {
  flushSync(() => root.render(<article ref={enterItem} />));
  const message = host.querySelector("article")!;
  animation(message).progress(0.3);
  preference.matches = true;
  preference.dispatchEvent(new Event("change"));
  expect(message.style.opacity).toBe("");
  expect(message.style.transform).toBe("");
  flushSync(() => root.render(<><Panel open /><div ref={enterItem} /></>));
  expect(host.childElementCount).toBe(2);
  expect(gsap.getTweensOf(host.children)).toHaveLength(0);
  expect(host.querySelector("[style]")).toBeNull();
  flushSync(() => root.render(<Panel open={false} />));
  expect(host.childElementCount).toBe(0);
});

it("关闭弹窗立即释放表单，重开及切换减少动态效果时清除退场层", () => {
  const toggle = (open: boolean) => flushSync(() => root.render(open ? (
    <div ref={enterDialog}><div /><div role="dialog"><input type="password" /></div></div>
  ) : null));
  const close = () => {
    const panel = host.querySelector<HTMLElement>("[role=dialog]")!;
    vi.spyOn(panel, "getBoundingClientRect").mockReturnValue(new DOMRect(40, 60, 320, 180));
    animation(panel).progress(0.5);
    toggle(false);
    expect(host.querySelector("input, [role=dialog]")).toBeNull();
    expect(host.querySelector<HTMLElement>(".dialog-exit")?.inert).toBe(true);
  };
  toggle(true);
  close();
  toggle(true);
  expect(host.querySelector(".dialog-exit")).toBeNull();
  close();
  preference.matches = true;
  preference.dispatchEvent(new Event("change"));
  expect(host.childElementCount).toBe(0);
  toggle(true);
  toggle(false);
  expect(host.childElementCount).toBe(0);
});

it("快速切换导航时高亮从当前位置继续，滚动时立即归位", async () => {
  const select = async (selected: number) => {
    flushSync(() => root.render(
      <div ref={enterNavigation}>
        <div className="nav-selection" />
        <nav>{[0, 1, 2].map(n => <a className="admin-nav-item" key={n} aria-current={n === selected ? "page" : undefined} />)}</nav>
      </div>,
    ));
    await Promise.resolve();
  };
  await select(0);
  const marker = host.querySelector<HTMLElement>(".nav-selection")!;
  host.querySelectorAll("a").forEach((link, index) => {
    vi.spyOn(link, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 40 * index, 160, 36));
  });
  await select(1);
  animation(marker).progress(0.2);
  vi.spyOn(marker, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 24, 160, 36));
  await select(2);
  expect(gsap.getProperty(marker, "y")).toBe(-56);
  host.querySelector("nav")!.dispatchEvent(new Event("scroll"));
  expect(marker.hasAttribute("data-moving")).toBe(false);
  expect(marker.hasAttribute("style")).toBe(false);
  expect(gsap.getTweensOf(marker)).toHaveLength(0);
});
