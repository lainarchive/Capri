import { describe, expect, it } from "vitest";
import type { BridgeLike } from "../state/store";
import { createStore } from "../state/store";
import { ensureCompareThreads } from "./CompareView";

describe("ensureCompareThreads", () => {
  it("opens both unloaded threads without changing the selected thread", async () => {
    const calls: { op: string; params: Record<string, unknown> }[] = [];
    const bridge = {
      connect: async () => {},
      onAny: () => () => {},
      onStatus: () => () => {},
      request: async (op: string, params: Record<string, unknown>) => {
        calls.push({ op, params });
        if (op === "thread.open") return {
          thread: String(params.thread),
          session_id: `session-${params.thread}`,
          title: String(params.thread),
          cwd: "/project",
          messages: [],
          running: false,
          model: params.thread === "one" ? "deepseek-v4.1-flash" : "gemma",
          provider: "provider",
          reasoning: "",
        };
        return {};
      },
    } as BridgeLike;
    const store = createStore(bridge);
    const selected = store.getState().ui.thread;

    await ensureCompareThreads(store, "bot", ["one", "two"]);

    expect(calls.filter((call) => call.op === "thread.open").map((call) => call.params.thread)).toEqual(["one", "two"]);
    expect(store.getState().chats["fold:bot:one"].model).toBe("deepseek-v4.1-flash");
    expect(store.getState().chats["fold:bot:two"].model).toBe("gemma");
    expect(store.getState().ui.thread).toBe(selected);
  });
});
