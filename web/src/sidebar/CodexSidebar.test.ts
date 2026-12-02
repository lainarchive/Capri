import { describe, expect, it } from "vitest";
import { initialState } from "../state/store";
import type { ThreadRow } from "../threads/types";
import { rowStatus } from "../threads/ThreadTree";
import { filterCodexThreads, groupCodexThreads } from "./CodexSidebar";

const row = (thread: string, cwd: string, last: number): ThreadRow => ({
  thread, title: thread, cwd, last, started_at: last, running: false, needs: false, message_count: 0,
});

describe("Codex sidebar thread groups", () => {
  it("groups projects separately from Chats and filters by title", () => {
    const rows = [row("alpha", "/work/app", 3), row("untitled-match", "", 2), row("beta", "/work/app", 1)];
    const groups = groupCodexThreads(rows);
    expect(groups.map(([folder]) => folder)).toEqual(["/work/app", ""]);
    expect(groups[0]?.[1].map((thread) => thread.thread)).toEqual(["alpha", "beta"]);
    expect(filterCodexThreads(rows, "untitled")).toEqual([rows[1]]);
  });

  it("uses running and needs-you states for row status", () => {
    const state = initialState();
    expect(rowStatus(state, "bot", row("live", "", 1))).toBe("idle");
    expect(rowStatus(state, "bot", { ...row("live", "", 1), running: true })).toBe("running");
    expect(rowStatus(state, "bot", { ...row("ask", "", 1), needs: true })).toBe("needs_you");
  });
});
