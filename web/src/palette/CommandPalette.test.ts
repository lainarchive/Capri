import { describe, expect, it, vi } from "vitest";
import { activatePaletteItem, fuzzyRank, layoutActionLabel, rankPalette, type PaletteItem } from "./CommandPalette";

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

  it("ranks exact, prefix, word-prefix, substring, and subsequence matches in that order", () => {
    const items: PaletteItem[] = [
      { id: "subsequence", group: "Threads", label: "Local actions next door", search: "", run: () => {} },
      { id: "substring", group: "Threads", label: "Island", search: "", run: () => {} },
      { id: "word-prefix", group: "Threads", label: "Open landing page", search: "", run: () => {} },
      { id: "prefix", group: "Threads", label: "Landscape guide", search: "", run: () => {} },
      { id: "exact", group: "Threads", label: "land", search: "", run: () => {} },
    ];
    expect(rankPalette(items, "land", ["subsequence"]).map((item) => item.id)).toEqual(["exact", "prefix", "word-prefix", "substring", "subsequence"]);
  });

  it("puts a matching landing-page thread above /plan for the `land` query", () => {
    const items: PaletteItem[] = [
      { id: "slash:plan", group: "Slash commands", label: "/plan", search: "plan", run: () => {} },
      { id: "thread:landing", group: "Threads", label: "Landing page", search: "", run: () => {} },
    ];
    expect(rankPalette(items, "land")[0]?.id).toBe("thread:landing");
  });

  it("activates the selected thread on Enter", () => {
    const open = vi.fn();
    const item: PaletteItem = { id: "thread:x", group: "Threads", label: "Thread", search: "", run: () => open("bot", "thread") };
    activatePaletteItem(item);
    expect(open).toHaveBeenCalledWith("bot", "thread");
  });

  it("names each layout action with its display name", () => {
    expect(layoutActionLabel("omher")).toBe("Switch to Omher layout");
    expect(layoutActionLabel("codex")).toBe("Switch to Codex layout");
    expect(layoutActionLabel("rail")).toBe("Switch to Rail layout");
  });
});
