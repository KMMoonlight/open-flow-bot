import { useMemo } from "react";
import type { Bot } from "@/types";
import { memberLabeler } from "./teamTimeline";

export function useBotNames(bots?: readonly Pick<Bot, "id" | "name">[] | null) {
  return useMemo(() => {
    const members = (bots ?? []).map(bot => ({ bot_id: bot.id, display_name: bot.name }));
    const label = memberLabeler(members);
    return new Map(members.map(({ bot_id, display_name }) => [bot_id, label(display_name, bot_id)]));
  }, [bots]);
}
