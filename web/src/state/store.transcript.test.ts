import { describe, expect, it } from "vitest";
import { changedFiles } from "../chat/changedFiles";
import { codexActivitySummary } from "../chat/activity/Activity.slot";
import { initialState, reduce } from "./store";

describe("reopened transcript activity", () => {
  it("restores tool summaries and changed-file cards from stored assistant rows", () => {
    const state = reduce(initialState(), {
      type: "chat.opened",
      bot: "fold:kami:thread-1",
      now: 20_000,
      res: {
        session_id: "thread-1",
        running: false,
        model: "m",
        provider: "p",
        reasoning: "",
        messages: [
          { id: "u1", role: "user", text: "Update the page", ts: 10 },
          {
            id: "a1",
            role: "assistant",
            text: "Updated the page.",
            ts: 20,
            tools: [
              { id: "read-1", name: "read_file", args: { path: "src/page.tsx" }, ok: true, output: "" },
              { id: "write-1", name: "write_file", args: { path: "src/page.tsx" }, ok: true, output: "" },
            ],
            changes: [{ path: "src/page.tsx", before: "old", after: "new\nline" }],
          },
        ],
      },
    });
    const items = state.chats["fold:kami:thread-1"]!.items;
    const activity = items.find((item) => item.kind === "activity");
    expect(activity?.kind).toBe("activity");
    if (activity?.kind !== "activity") return;
    expect(codexActivitySummary(activity.turn, false, 20_000)).toBe("Explored 1 file · Edited 1 file");
    expect(changedFiles(activity.turn)).toMatchObject([{ path: "src/page.tsx", added: 2, removed: 1 }]);
    expect(items.findIndex((item) => item.kind === "activity")).toBeLessThan(items.findIndex((item) => item.id === "a1"));
  });

  it("restores checkpoint diffs for stored tool rows without changes", () => {
    const state = reduce(initialState(), {
      type: "chat.opened",
      bot: "fold:kami:thread-1",
      now: 20_000,
      res: {
        session_id: "thread-1",
        running: false,
        model: "m",
        provider: "p",
        reasoning: "",
        messages: [
          { id: "9664f277-734b-4d68-bd9b-59d037e4b038", role: "user", text: "Update the files", ts: 10 },
          {
            id: "2dae57d3-3998-4f81-b034-2a38d932c185",
            role: "assistant",
            text: "Updated both files.",
            ts: 20,
            tools: [
              { id: "read-1", name: "list_dir", args: { path: "." }, ok: true, output: "" },
              { id: "read-2", name: "read_file", args: { path: "menu.js" }, ok: true, output: "" },
              { id: "write-1", name: "write_file", args: { path: "menu.js" }, ok: true, output: "" },
              { id: "write-2", name: "write_file", args: { path: "styles.css" }, ok: true, output: "" },
            ],
            turn_diffs: [
              { path: "menu.js", kind: "update", lines: ["@@ -1 +1 @@", "-old", "+new"], added: 1, removed: 1 },
              { path: "styles.css", kind: "update", lines: ["@@ -1 +6 @@", "-old", "+new", "+a", "+b", "+c", "+d", "+e"], added: 6, removed: 1 },
            ],
          },
        ],
      },
    });
    const items = state.chats["fold:kami:thread-1"]!.items;
    const activity = items.find((item) => item.kind === "activity");
    expect(activity?.kind).toBe("activity");
    if (activity?.kind !== "activity") return;
    expect(changedFiles(activity.turn)).toMatchObject([
      { path: "menu.js", added: 1, removed: 1 },
      { path: "styles.css", added: 6, removed: 1 },
    ]);
    expect(changedFiles(activity.turn).reduce((sum, file) => sum + file.added, 0)).toBe(7);
    expect(changedFiles(activity.turn).reduce((sum, file) => sum + file.removed, 0)).toBe(2);
    expect(items.findIndex((item) => item.kind === "activity")).toBeLessThan(items.findIndex((item) => item.id === "2dae57d3-3998-4f81-b034-2a38d932c185"));
  });
});
