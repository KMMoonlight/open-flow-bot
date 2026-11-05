import { Bot, Code2, Compass, Feather, Sparkles } from "lucide-react";
import type { Bot as BotType } from "@/types";

const colors = ["indigo", "amber", "teal", "violet", "rose"];
export function botName(bot?: Pick<BotType, "name"> | null) {
  return !bot || bot.name === "Default" ? "默认助手" : bot.name;
}
export function BotAvatar({ bot, size = "md" }: { bot?: Pick<BotType, "id" | "name"> | null; size?: "sm" | "md" | "lg" | "xl" }) {
  const name = bot?.name ?? "";
  const Icon = /写|文|writer/i.test(name) ? Feather : /代码|程序|code/i.test(name) ? Code2 : /研究|资料|research/i.test(name) ? Compass : name === "Default" || !bot ? Sparkles : Bot;
  const hash = [...(bot?.id ?? "")].reduce((sum, char) => sum + char.charCodeAt(0), 0);
  const color = name === "Default" || !bot ? "indigo" : colors[hash % colors.length];
  return <span className={`ws-avatar ws-avatar-${size} ws-avatar-${color}`} aria-hidden="true"><Icon strokeWidth={1.65} /></span>;
}
