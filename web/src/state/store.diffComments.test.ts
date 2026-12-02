import { describe, expect, it } from "vitest";
import { composeDiffComments } from "../threads/diffComments";
import { threadKey } from "../threads/types";
import { createStore, type BridgeLike } from "./store";
import type { BridgeEvent } from "../lib/protocol";
import type { BridgeStatus } from "../lib/bridge";

describe("diff review comments", () => {
  it("composes one bullet per comment with the selected line context", () => {
    expect(composeDiffComments([
      { id: "1", path: "src/a.ts", side: "new", line: 4, lineText: "const value = 1;", comment: "Use a clearer name." },
      { id: "2", path: "src/b.ts", side: "old", line: 8, lineText: "return null;", comment: "Can this be removed?" },
    ])).toBe("Review comments:\n- src/a.ts:4 (new): Use a clearer name.\n  > const value = 1;\n- src/b.ts:8 (old): Can this be removed?\n  > return null;");
  });

  it("sends drafts through threadSend and clears the sent comments", async () => {
    const calls: { op: string; params: Record<string, unknown> }[] = [];
    const bridge: BridgeLike = {
      connect: async () => {},
      onAny: () => () => {},
      onStatus: () => () => {},
      request: (async (op: string, params: Record<string, unknown>) => {
        calls.push({ op, params });
        return {};
      }) as BridgeLike["request"],
    };
    const store = createStore(bridge);
    const comment = { id: "1", path: "src/a.ts", side: "new" as const, line: 4, lineText: "const value = 1;", comment: "Use a clearer name." };
    store.actions.addDiffComment("kami", "thread-1", comment);

    await store.actions.sendDiffComments("kami", "thread-1");

    expect(calls).toContainEqual({
      op: "chat.send",
      params: { bot: "kami", session: "thread-1", text: "Review comments:\n- src/a.ts:4 (new): Use a clearer name.\n  > const value = 1;" },
    });
    expect(store.getState().diffComments[threadKey("kami", "thread-1")]).toEqual([]);
  });

  it("keeps drafts when sending fails", async () => {
    const bridge: BridgeLike = {
      connect: async () => {},
      onAny: () => () => {},
      onStatus: () => () => {},
      request: (async () => {
        throw new Error("offline");
      }) as BridgeLike["request"],
    };
    const store = createStore(bridge);
    const comment = { id: "1", path: "src/a.ts", side: "new" as const, line: 4, lineText: "const value = 1;", comment: "Keep this draft." };
    store.actions.addDiffComment("kami", "thread-1", comment);

    await store.actions.sendDiffComments("kami", "thread-1");

    expect(store.getState().diffComments[threadKey("kami", "thread-1")]).toEqual([comment]);
  });

  it("queues a busy-thread batch and clears its drafts", async () => {
    const calls: string[] = [];
    let onEvent: (event: BridgeEvent) => void = () => {};
    const bridge: BridgeLike = {
      connect: async () => {},
      onAny: (handler) => { onEvent = handler; return () => {}; },
      onStatus: (_handler: (status: BridgeStatus) => void) => () => {},
      request: (async (op: string) => {
        calls.push(op);
        if (op === "hello") return { bridge: "mock", version: "test", hermes: { home: "/h" } };
        if (op === "bots.list") return { bots: [{ name: "kami", display_name: "kami", is_default: false, model: "m", provider: "p", description: "", status: "online", running: false }] };
        if (op === "chat.open") return { session_id: "thread-1", messages: [], running: false, model: "m", provider: "p", reasoning: "high" };
        if (op === "chat.steer") return { status: "rejected" };
        return {};
      }) as BridgeLike["request"],
    };
    const store = createStore(bridge);
    await store.actions.init();
    await store.actions.openThread("kami", "thread-1");
    onEvent({ event: "turn.start", bot: "kami", session: "thread-1" });
    const comment = { id: "1", path: "src/a.ts", side: "new" as const, line: 4, lineText: "const value = 1;", comment: "Keep this queued." };
    store.actions.addDiffComment("kami", "thread-1", comment);

    await store.actions.sendDiffComments("kami", "thread-1");

    const chat = store.getState().chats[threadKey("kami", "thread-1")];
    expect(chat?.queue).toHaveLength(1);
    expect(chat?.items.some((item) => item.kind === "user" && item.text.startsWith("Review comments:"))).toBe(true);
    expect(calls).not.toContain("chat.send");
    expect(store.getState().diffComments[threadKey("kami", "thread-1")]).toEqual([]);
  });
});
