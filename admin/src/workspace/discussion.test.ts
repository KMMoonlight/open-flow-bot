import { describe, expect, it } from "vitest";
import { namedDiscussion } from "./discussion";

describe("direct chat discussion", () => {
  const peers = [{ id: "dev", name: "开发" }, { id: "qa", name: "审查" }, { id: "b", name: "B" }];
  it("resolves named recipients from ordinary messages", () => {
    expect(namedDiscussion("你和 B Bot 讨论一下这个该怎么做", peers)).toEqual([peers[2]]);
    expect(namedDiscussion("请跟b讨论下这个", peers)).toEqual([peers[2]]);
    expect(namedDiscussion("Discuss this with B", peers)).toEqual([peers[2]]);
    expect(namedDiscussion("让开发和审查分工", peers)).toEqual(peers.slice(0, 2));
    const specialist = { id: "senior", name: "审查助手" };
    expect(namedDiscussion("请和审查助手商量", [...peers, specialist])).toEqual([specialist]);
    const security = { id: "security", name: "安全审查" };
    expect(namedDiscussion("请跟安全审查讨论", [...peers, security])).toEqual([security]);
    expect(namedDiscussion("请跟安全审查讨论", peers, security)).toEqual([]);
    expect(namedDiscussion("请和审查讨论", [...peers, { id: "other", name: "审查" }])).toEqual([]);
  });
  it.each(["不要和开发讨论", "别跟 B 讨论", "和 ABC 讨论", "和 Bot 讨论", "讨论审查制度", "请审查代码，看看有什么问题", "> 和B讨论", "/other 和B讨论", "a task for B"])("keeps %s private", text => {
    expect(namedDiscussion(text, peers)).toEqual([]);
  });
});
