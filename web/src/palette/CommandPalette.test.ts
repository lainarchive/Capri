import { describe, expect, it, vi } from "vitest";
import { activatePaletteItem, fuzzyRank, rankPalette, type PaletteItem } from "./CommandPalette";

describe("command palette", () => {
  it("ranks fuzzy subsequences and keeps recent items first", () => {
    const items: PaletteItem[] = [
      { id: "thread:a", group: "Threads", label: "Build mission control", search: "", run: () => {} },
      { id: "thread:b", group: "Threads", label: "Review panel", search: "", run: () => {} },
    ];
    expect(fuzzyRank("Mission Control", "mc")).not.toBeNull();
    expect(rankPalette(items, "mc")[0]?.id).toBe("thread:a");
    expect(rankPalette(items, "", ["thread:b"])[0]?.id).toBe("thread:b");
  });

  it("activates the selected thread on Enter", () => {
    const open = vi.fn();
    const item: PaletteItem = { id: "thread:x", group: "Threads", label: "Thread", search: "", run: () => open("bot", "thread") };
    activatePaletteItem(item);
    expect(open).toHaveBeenCalledWith("bot", "thread");
  });
});
