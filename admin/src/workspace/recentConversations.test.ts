import { describe, expect, it } from "vitest";
import { recentConversations } from "./recentConversations";

const chat = (id: string, revision_of?: string, bot_id="bot") => ({
  id, title:"修改交付结果", bot_id, created_at:"", updated_at:"", last_message:"", revision_of,
});

describe("recent conversation navigation",()=>{
  it("keeps one source in the most recent position for an isolated revision chain",()=>{
    const all = [chat("third","second"), chat("another"), chat("second","first"), chat("first")];
    const recent = recentConversations(all, "third");
    expect(recent.current).toBe("first");
    expect(recent.items.map(c=>c.id)).toEqual(["first","another"]);
    expect(all).toHaveLength(4);
  });
  it("keeps unrelated chats even with identical titles, missing parents, or a bad link",()=>{
    const all = [chat("old","archived"),chat("a","b"),chat("b","a"),chat("other","old","bot-2")];
    expect(recentConversations(all,"other")).toEqual({items:all,current:"other"});
  });
});
