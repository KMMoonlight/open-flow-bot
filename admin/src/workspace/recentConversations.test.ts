import { describe, expect, it } from "vitest";
import { recentConversations, unreadByBot } from "./recentConversations";

const chat = (id: string, revision_of?: string, bot_id="bot") => ({
  id, title:"修改交付结果", bot_id, created_at:"", updated_at:"", last_message:"", revision_of,
});

describe("recent conversation navigation",()=>{
  it("sums each assistant's unread replies once and opens its newest unread conversation", () => {
    const all = [
      {...chat("pinned"), pinned_at:"2027-01-01", updated_at:"2026-12-28"},
      {...chat("read"), updated_at:"2027-01-01"},
      {...chat("revision","source"), updated_at:"2026-12-31"},
      {...chat("source"), updated_at:"2026-12-27"},
      chat("other", undefined, "bot-2"),
    ];
    const unread = new Map([["pinned",99],["source",2],["revision",1],["other",3]]);
    const grouped = () => unreadByBot(recentConversations(all, undefined, unread, "recent").items);
    expect(grouped().get("bot")).toEqual({count:102, conversationId:"source"});
    expect(grouped().get("bot-2")).toEqual({count:3, conversationId:"other"});
    unread.delete("revision");
    unread.delete("source");
    expect(grouped().get("bot")).toEqual({count:99, conversationId:"pinned"});
    unread.clear();
    expect(grouped().size).toBe(0);
  });
  it("keeps pinned revisions reachable without changing which conversation the assistant resumes",()=>{
    const all = [
      {...chat("second","first"), pinned_at:"2026-12-31", updated_at:"2026-12-27"},
      {...chat("new"), updated_at:"2026-12-30"},
      {...chat("first"), updated_at:"2026-12-26"},
    ];
    const unread = new Map([["first",1],["second",2]]);
    const recent = recentConversations(all, "second", unread, "recent");
    expect(recent.current).toBe("second");
    expect(recent.items.map(item=>item.id)).toEqual(["new","second","first"]);
    expect(recentConversations(all, undefined, unread).items.map(item=>[item.id,item.unreadCount])).toEqual([
      ["second",2],["new",undefined],["first",1],
    ]);
  });
  it("adds unread replies to the source once and keeps identical titles separate",()=>{
    const all = [chat("third","second"),chat("another"),chat("second","first"),chat("first")];
    const unread = new Map([["first",1],["second",2],["third",3],["another",4]]);
    const grouped = recentConversations(all, undefined, unread);
    expect(grouped.items.map(item => [item.id,item.unreadCount])).toEqual([["first",6],["another",4]]);
    expect(recentConversations(all).items[0].unreadCount).toBeUndefined();
  });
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
