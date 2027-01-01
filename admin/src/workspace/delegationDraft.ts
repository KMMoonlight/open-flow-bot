import { tr } from "@/i18n";
import type { Bot } from "@/types";

type Member = Pick<Bot, "id" | "name">;
export type Assignment = { owner: string; goal: string };

export function namedAssignments(text: string, members: Member[]): Assignment[] {
  if (!/[@＠]/.test(text)) return [];
  const longest = members.filter((m) => m.name).sort((a, b) => b.name.length - a.name.length);
  const mentions: { owner: string; start: number; end: number }[] = [];
  for (const match of text.matchAll(/[@＠]/gu)) {
    const start = match.index;
    if (start < (mentions.at(-1)?.end ?? 0) || (start > 0 && /[\w.+-]/.test(text[start - 1]))) continue;
    const bot = longest.find(({ name }) => {
      if (!text.startsWith(name, start + 1)) return false;
      return !/\w$/.test(name) || !/^\w/.test(text[start + 1 + name.length] ?? "");
    });
    if (bot) mentions.push({ owner: bot.id, start, end: start + 1 + bot.name.length });
  }
  const tasks = new Map<string, string>();
  for (const [index, mention] of mentions.entries()) {
    const request = text
      .slice(mention.end, mentions[index + 1]?.start)
      .trim()
      .replace(/^[，、,:：]\s*|[，、,。；;]\s*$/g, "");
    const { owner } = mention;
    tasks.set(owner, [tasks.get(owner), request].filter(Boolean).join("；"));
  }
  return Array.from(tasks, ([owner, goal]) => ({ owner, goal }));
}

export function initialAssignments(source: string, named: Assignment[], bots: Member[], bot: string) {
  const verify = /独立复核|独立审查|交叉验证|再.*复核|然后.*审查/.test(source);
  const reviewers = bots.filter((b) => b.id !== bot);
  const second = reviewers.find((b) => /审查|复核|审阅|review/i.test(b.name)) ?? reviewers[0];
  const tasks = [...named];
  if (!tasks.length || (verify && tasks.length === 1)) {
    if (tasks[0]?.owner !== bot) tasks.unshift({ owner: bot, goal: "" });
    if (tasks.length === 1 && second) tasks.push({ owner: second.id, goal: "" });
  }
  return tasks.map(({ owner, goal }, i) => ({
    owner,
    goal:
      goal || (!i ? tr("分析主要问题并提供依据") : verify ? tr("独立核对前一步的结论、遗漏和证据") : tr("从另一角度评估可行性和风险")),
    depends: i && verify ? ["part1"] : [],
  }));
}
