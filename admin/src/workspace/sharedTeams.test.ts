import { afterEach, describe, expect, it, vi } from "vitest";
import { api, ApiError } from "@/api";
import { enqueue, outbound, pendingMessages, type SharedDraft } from "./teamOutbox";
import { mergeRoom, publication, readRoom, teamBase, teamSources, type RoomPage } from "./sharedTeams";

function page(seq: number, membership_id = "member"): RoomPage {
  return {
    team: {
      id: "st-room", name: "公开群名", coordinator_id: "private-bot", allow_files: true,
      auto_approve_executors: true, revision: 8, created_at: "", updated_at: "", my_role: "owner",
      my_status: "active", owner_name: "甲", shared: true, people_count: 1, pending_approvals: 0,
    },
    members: [{ bot_id: "private-bot", display_name: "公开助手", role: "核对", avatar: "/private/path", enabled: true, available: true, allow_files: true }],
    messages: [{ id: "m" + seq, seq, role: "user", author_id: "u", display_name: "甲", content: "私有正文",
      mentions: [], files: [], quotes: [], created_at: "" }],
    people: [], assignments: [], cursor: seq + 88, membership_id, has_more: seq > 1, has_boards: false,
    active: false, can_send: true, can_manage: true,
  };
}

function storage(): Storage {
  const map = new Map<string, string>();
  return {
    get length() { return map.size; },
    clear: () => map.clear(),
    key: index => Array.from(map.keys())[index] ?? null,
    getItem: key => map.get(key) ?? null,
    removeItem: key => { map.delete(key); },
    setItem: (key, value) => { map.set(key, value); },
  };
}

afterEach(() => vi.restoreAllMocks());

describe("共享群", () => {
  it("首次邀请只发布公开资料并分配独立标识", () => {
    const { body, mapping } = publication(page(1));
    expect(body.coordinator_id).toMatch(/^public-/);
    expect(mapping[body.coordinator_id!]).toBe("private-bot");
    expect(body.members[0]).toMatchObject({ display_name: "公开助手", role: "核对", avatar: null, allow_files: false });
    expect(body.allow_files).toBe(false);
    expect(body.auto_approve_executors).toBe(false);
    expect(JSON.stringify(body)).not.toMatch(/private|私有正文|author_id|messages|assignments/);
  });

  it("桌面端始终读取本机群聊，开启共享后同时读取网关群聊", async () => {
    const load = vi.spyOn(api, "get").mockResolvedValue([]);
    const signal = new AbortController().signal;
    await teamSources("token", signal, true);
    expect(load).toHaveBeenCalledTimes(2);
    expect(load).toHaveBeenCalledWith("/v1/teams", "token", undefined, signal);
    expect(load).toHaveBeenCalledWith("/v1/shared-teams", "token", undefined, signal);
    load.mockClear();
    await teamSources("token", signal, false);
    expect(load).toHaveBeenCalledTimes(1);
    expect(load).toHaveBeenLastCalledWith("/v1/teams", "token", undefined, signal);
    expect(teamBase("local")).toBe("/v1/teams/local");
    expect(teamBase("st-room")).toBe("/v1/shared-teams/st-room");
  });

  it("发件箱保留顺序、版本、收件人和附件，重试使用原编号", () => {
    const store = storage();
    const draft: SharedDraft = {
      client_msg_id: "z", revision: 7, text: "补发", mentions: [], person_mentions: ["person"],
      quote_ids: ["m"], files: [{ id: "tf-old", name: "old.md", size: 8 }, { id: "local", name: "new.txt", size: 1, base64: "YQ==" }],
    };
    enqueue("member", draft, store);
    enqueue("member", { ...draft, client_msg_id: "a" }, store);
    enqueue("member", { ...draft, text: "变更" }, store);
    expect(pendingMessages("other", store)).toEqual([]);
    const entries = pendingMessages("member", store);
    expect(entries.map(e => e.draft.client_msg_id)).toEqual(["z", "a"]);
    expect(outbound(entries[0].draft)).toEqual({
      text: "补发", client_msg_id: "z", revision: 7, mentions: [], person_mentions: ["person"], quote_ids: ["m"],
      attachments: [{ id: "tf-old" }, { name: "new.txt", base64: "YQ==" }],
    });
  });

  it("成员关系变化时清除旧历史，撤权后停止读取", async () => {
    const old = page(1);
    const joined = page(3, "new");
    expect(mergeRoom(old, joined)).toBe(joined);
    const get = vi.spyOn(api, "get")
      .mockRejectedValueOnce(new ApiError(409, "stale", "请刷新"))
      .mockResolvedValueOnce(joined)
      .mockRejectedValueOnce(new ApiError(404, "removed", "已移除"));
    const signal = new AbortController().signal;
    expect(await readRoom("st-room", "token", signal, old)).toBe(joined);
    expect(get).toHaveBeenNthCalledWith(1, "/v1/shared-teams/st-room/events", "token", { after: 89, membership_id: "member" }, signal);
    expect(await readRoom("st-room", "token", signal, joined)).toBeNull();
  });

  it("断线后补齐超过一页且序号不连续的群消息", async () => {
    vi.spyOn(api, "get")
      .mockResolvedValueOnce({ events: [{ seq: 112 }], membership_id: "member" })
      .mockResolvedValueOnce(page(75))
      .mockResolvedValueOnce(page(32))
      .mockResolvedValueOnce(page(1));
    const result = await readRoom("st-room", "t", new AbortController().signal, page(1));
    expect(result?.messages.map(m => m.seq)).toEqual([1, 32, 75]);
    expect(result?.cursor).toBe(163);
  });

  it("断线时设置变动仍补到原阅读位置，保留最新角色", async () => {
    const old = page(1);
    old.team.revision--;
    old.team.my_role = "observer";
    vi.spyOn(api, "get")
      .mockResolvedValueOnce({ events: [], membership_id: "member" })
      .mockResolvedValueOnce(page(105))
      .mockResolvedValueOnce(page(52))
      .mockResolvedValueOnce(page(1));
    const result = await readRoom("st-room", "t", new AbortController().signal, old);
    expect(result?.messages.map(m => m.seq)).toEqual([1, 52, 105]);
    expect(result?.team.my_role).toBe("owner");
  });

  it("重新打开群时从服务端已读位置连续补收", async () => {
    vi.spyOn(api, "get")
      .mockResolvedValueOnce({ ...page(105), read_seq: 45 })
      .mockResolvedValueOnce(page(52))
      .mockResolvedValueOnce(page(43));
    const result = await readRoom("st-room", "t", new AbortController().signal, null);
    expect(result?.messages.map(m => m.seq)).toEqual([43, 52, 105]);
    expect(result?.read_seq).toBe(45);
  });
});
