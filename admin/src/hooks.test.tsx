import { act, useLayoutEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invalidate, useAsync } from "@/hooks";
import { useChatFeed } from "@/workspace/useChatFeed";
import { useConversationQueue } from "@/workspace/useConversationQueue";
import type { QueueResponse } from "@/api-types/QueueResponse";
import type { Message, Turn } from "@/types";

let root: Root;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  root = createRoot(document.createElement("div"));
});

afterEach(async () => {
  await act(() => root.unmount());
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("useAsync", () => {
  it("clears old queries, cancels stale reads and protects a newer mutation", async () => {
    const loads: { signal: AbortSignal; resolve: (value: string) => void }[] = [];
    let result!: ReturnType<typeof useAsync<string>>;
    function Probe({ id }: { id: string }) {
      const state = useAsync((signal) => new Promise<string>((resolve) => {
        loads.push({ signal, resolve });
      }), [id]);
      useLayoutEffect(() => { result = state; });
      return null;
    }

    await act(() => root.render(<Probe id="first" />));
    await act(() => loads[0].resolve("first result"));
    expect(result.data).toBe("first result");
    await act(() => result.reload());
    expect(result.loading).toBe(true);
    expect(result.data).toBe("first result");
    await act(() => root.render(<Probe id="second" />));
    expect(result.data).toBeNull();
    expect(loads[1].signal.aborted).toBe(true);
    await act(() => loads[1].resolve("stale"));
    expect(result.loading).toBe(true);
    expect(result.data).toBeNull();
    await act(() => result.setData("saved"));
    await act(() => loads[2].resolve("older than saved"));
    expect(result.data).toBe("saved");
    expect(result.loading).toBe(false);
  });

  it("invalidates only active subscribers for the changed resource", async () => {
    const bots = vi.fn(async () => "bots");
    const conversations = vi.fn(async () => "conversations");
    function Probe() {
      useAsync(bots, [], "bots");
      useAsync(conversations, [], "conversations");
      return null;
    }
    await act(() => root.render(<Probe />));
    await act(() => invalidate("bots"));
    expect(bots).toHaveBeenCalledTimes(2);
    expect(conversations).toHaveBeenCalledTimes(1);
    await act(() => invalidate("conversations"));
    expect(conversations).toHaveBeenCalledTimes(2);
    expect(bots).toHaveBeenCalledTimes(2);
  });

  it("can recover from a failed request without retaining the old error", async () => {
    const loader = vi.fn(async () => 42).mockRejectedValueOnce(new Error("offline"));
    let result!: ReturnType<typeof useAsync<number>>;
    function Probe() {
      const state = useAsync(loader, []);
      useLayoutEffect(() => { result = state; });
      return null;
    }
    await act(() => root.render(<Probe />));
    expect(result.error).toBe("offline");
    expect(result.loading).toBe(false);
    await act(() => result.reload());
    expect(result.data).toBe(42);
    expect(result.error).toBeNull();
  });
});

class TestSocket {
  static instances: TestSocket[] = [];
  onmessage?: (event: { data: string }) => void;
  onclose?: () => void;
  constructor() { TestSocket.instances.push(this); }
  emit(frame: object) { this.onmessage?.({ data: JSON.stringify(frame) }); }
  close() { this.onclose?.(); }
}

const message = (seq: number, draft?: string) => ({
  id: "m" + seq, seq, conversation_id: "conv", turn_id: "turn", role: "assistant",
  is_draft: draft !== undefined, draft_content: draft ?? null, content: draft === undefined ? "saved" : "",
} as Message);
const draftEvent = {
  type: "event", event: "message.draft", seq: 101, conversation_id: "conv",
  message_seq: 201, turn_id: "turn", payload: { message_id: "m201" },
};
const delta = (text: string) => ({ type: "delta", turn_id: "turn", message_id: "m201", delta: text });

describe("useChatFeed", () => {
  const syncQueue = vi.fn();
  let feed: ReturnType<typeof useChatFeed>;
  let history: Message[];
  let status: Turn["status"];
  function Probe() {
    const state = useChatFeed("conv", "fixture", null, syncQueue);
    useLayoutEffect(() => { feed = state; });
    return null;
  }

  beforeEach(async () => {
    vi.useFakeTimers();
    vi.spyOn(document, "hidden", "get").mockReturnValue(false);
    TestSocket.instances = [];
    syncQueue.mockClear();
    vi.stubGlobal("WebSocket", TestSocket);
    history = Array.from({ length: 200 }, (_, i) => message(i + 1));
    status = "running";
    vi.stubGlobal("fetch", vi.fn(async (path: string) => Response.json(
      path.startsWith("/v1/turns/") ? { id: "turn", status }
        : { messages: history, has_more: true },
    )));
    await act(() => root.render(<Probe />));
  });

  it("coalesces receipt and progress updates by conversation and refreshes deletions", async () => {
    const socket = TestSocket.instances[0];
    const receipts = vi.fn(), executions = vi.fn();
    window.addEventListener("wency:invalidate:instructions", receipts);
    window.addEventListener("wency:invalidate:executions", executions);
    try {
      await act(async () => {
        socket.emit({ ...draftEvent, event: "instruction.changed", conversation_id: "other" });
        socket.emit({ ...draftEvent, event: "tool.started" });
        socket.emit({ ...draftEvent, event: "tool.finished" });
        await vi.advanceTimersByTimeAsync(125);
      });
      expect(executions).toHaveBeenCalledTimes(1);
      expect(receipts).toHaveBeenCalledTimes(0);
      for (const event of ["instruction.changed", "message.deleted", "turn.completed"]) {
        await act(async () => {
          socket.emit({ ...draftEvent, event });
          await vi.advanceTimersByTimeAsync(125);
        });
      }
      expect(receipts).toHaveBeenCalledTimes(3);
      expect(executions).toHaveBeenCalledTimes(4);
    } finally {
      window.removeEventListener("wency:invalidate:instructions", receipts);
      window.removeEventListener("wency:invalidate:executions", executions);
    }
  });

  it("keeps earlier pages, merges a streaming prefix once and ignores frames after completion", async () => {
    const socket = TestSocket.instances[0];
    expect(feed.initialSeq).toBe(200);
    await act(() => {
      feed.setMessages(current => [message(0), ...current]);
      socket.emit(draftEvent);
      socket.emit(delta("hello"));
    });
    history = [...history.slice(1), message(201, "he")];
    await act(() => feed.refresh());
    expect(feed.messages).toHaveLength(202);
    expect(feed.messages[0].seq).toBe(0);
    expect(feed.messages.at(-1)?.draft_content).toBe("hello");
    status = "completed";
    history[199] = message(201);
    await act(() => feed.refresh());
    await act(() => {
      socket.emit(delta("late"));
      socket.emit({ ...draftEvent, message_seq: 202, payload: { message_id: "late" } });
    });
    expect(feed.messages).toHaveLength(202);
    expect(feed.messages.at(-1)?.content).toBe("saved");
    expect(feed.initialSeq).toBe(200);
  });

  it("resyncs from REST after reconnect and discards frames from the old socket", async () => {
    const old = TestSocket.instances[0];
    await act(() => {
      old.emit(draftEvent);
      old.emit(delta("hel"));
      old.close();
    });
    expect(feed.reconnecting).toBe(true);
    history = [...history.slice(1), message(201, "hello")];
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
    const current = TestSocket.instances[1];
    await act(() => {
      current.emit({ type: "hello", server_seq: 102 });
      old.emit({ ...draftEvent, seq: 104 });
      old.emit(delta("unrelated reply"));
      current.emit(delta("lo"));
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(120); });
    expect(feed.reconnecting).toBe(false);
    expect(feed.messages.at(-1)?.draft_content).toBe("hello");
    expect(feed.messages.filter(m => m.seq === 201)).toHaveLength(1);
  });

  it("keeps one reconnect loop across repeated disconnects and stops it on unmount", async () => {
    for (let i = 0; i < 100; i++) {
      await act(async () => {
        TestSocket.instances[i].close();
        await vi.advanceTimersByTimeAsync(1000);
        TestSocket.instances[i + 1].emit({ type: "hello", server_seq: i });
        await vi.advanceTimersByTimeAsync(120);
      });
      expect(feed.messages).toHaveLength(200);
      expect(feed.reconnecting).toBe(false);
    }
    expect(TestSocket.instances).toHaveLength(101);
    await act(() => {
      TestSocket.instances[100].close();
      root.render(null);
    });
    const requests = vi.mocked(fetch).mock.calls.length;
    await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
    expect(TestSocket.instances).toHaveLength(101);
    expect(vi.mocked(fetch).mock.calls).toHaveLength(requests);
  });

  it("syncs the queue on a new connection, matching live event and restored visibility only", async () => {
    const socket = TestSocket.instances[0];
    const change = { type: "event", event: "queue.changed", seq: 9, conversation_id: "conv", payload: { revision: 2 } };
    await act(() => {
      socket.emit({ type: "hello", server_seq: 8 });
      socket.emit({ ...change, seq: 8 });
      socket.emit({ ...change, conversation_id: "other" });
    });
    expect(syncQueue).toHaveBeenCalledTimes(1);
    await act(() => socket.emit(change));
    expect(syncQueue).toHaveBeenCalledTimes(2);
    await act(() => { document.dispatchEvent(new Event("visibilitychange")); });
    expect(syncQueue).toHaveBeenCalledTimes(3);
    await act(() => { socket.close(); socket.emit({ ...change, seq: 10 }); });
    expect(syncQueue).toHaveBeenCalledTimes(3);
  });
});

describe("useConversationQueue", () => {
  let queue: ReturnType<typeof useConversationQueue>;
  let pending: Array<{ path: string; signal?: AbortSignal; respond: (response: Response) => void }>;
  const snapshot = (revision: number): QueueResponse => ({
    revision, enabled: true, dispatch_enabled: true, items: [], receipt: null,
    pause_reason: null, predecessor_id: null, blocked_item_id: null,
  });
  function Probe({ id }: { id: string }) {
    const state = useConversationQueue(id, "fixture");
    useLayoutEffect(() => { queue = state; });
    return null;
  }
  beforeEach(async () => {
    vi.spyOn(document, "hidden", "get").mockReturnValue(false);
    pending = [];
    vi.stubGlobal("fetch", vi.fn((path: string, opts: RequestInit) =>
      new Promise<Response>(respond => pending.push({ path, signal: opts.signal ?? undefined, respond }))));
    await act(() => root.render(<Probe key="one" id="one" />));
  });

  it("keeps a newer snapshot when a slow mutation or GET resolves after a dispatch", async () => {
    await act(() => pending[0].respond(Response.json(snapshot(1))));
    let write!: Promise<QueueResponse>;
    await act(() => {
      write = queue.add({ text: "later", attachments: [], client_msg_id: "first" });
      queue.refresh();
      queue.refresh();
    });
    expect(pending[2].signal?.aborted).toBe(true);
    expect(queue.saving).toBe(true);
    await act(() => pending[3].respond(Response.json(snapshot(3))));
    await act(async () => {
      pending[2].respond(Response.json(snapshot(1)));
      pending[1].respond(Response.json(snapshot(2)));
      await write;
    });
    expect(queue.data?.revision).toBe(3);
    expect(queue.saving).toBe(false);
  });

  it("rejects stale writes and reconciles from GET without a second mutation", async () => {
    await act(() => pending[0].respond(Response.json(snapshot(4))));
    await act(async () => {
      const conflict = queue.pause(4);
      pending[1].respond(Response.json({ detail: "待发列表已变化" }, { status: 409 }));
      await expect(conflict).rejects.toThrow("待发列表已变化");
    });
    expect(pending.map(req => req.path)).toEqual([
      "/v1/conversations/one/queue", "/v1/conversations/one/queue/pause", "/v1/conversations/one/queue",
    ]);
    await act(() => pending[2].respond(Response.json(snapshot(5))));
    expect(queue.data?.revision).toBe(5);
  });

  it("discards prior account or conversation requests, even if transport ignores abort", async () => {
    await act(() => root.render(<Probe key="two" id="two" />));
    expect(pending[0].signal?.aborted).toBe(true);
    await act(() => pending[1].respond(Response.json(snapshot(1))));
    await act(() => pending[0].respond(Response.json(snapshot(100))));
    expect(queue.data?.revision).toBe(1);
  });
});
