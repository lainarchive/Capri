import { describe, expect, it, vi } from "vitest";
import { activatePaletteItem, fuzzyRank, groupPalette, layoutActionLabel, rankPalette, threadPaletteHint, type PaletteItem } from "./CommandPalette";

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
      { id: "subsequence", group: "Threads", label: "l-a-n-d", search: "", run: () => {} },
      { id: "substring", group: "Threads", label: "Island", search: "", run: () => {} },
      { id: "word-prefix", group: "Threads", label: "Open landing page", search: "", run: () => {} },
      { id: "prefix", group: "Threads", label: "Landscape guide", search: "", run: () => {} },
      { id: "exact", group: "Threads", label: "land", search: "", run: () => {} },
    ];
    expect(rankPalette(items, "land", ["subsequence"]).map((item) => item.id)).toEqual(["exact", "prefix", "word-prefix", "substring", "subsequence"]);
  });

  it("orders each group by its best-ranked item and preserves score and recency inside it", () => {
    const items: PaletteItem[] = [
      { id: "slash:trail", group: "SLASH COMMANDS", label: "trail", search: "", run: () => {} },
      { id: "actions:work", group: "ACTIONS", label: "Rail work", search: "", run: () => {} },
      { id: "slash:exact", group: "SLASH COMMANDS", label: "rail", search: "", run: () => {} },
      { id: "actions:projects", group: "ACTIONS", label: "Rail projects", search: "", run: () => {} },
    ];
    const groups = groupPalette(rankPalette(items, "rail", ["actions:projects", "actions:work"]));

    expect(groups.map((group) => group.name)).toEqual(["SLASH COMMANDS", "ACTIONS"]);
    expect(groups[0]?.items.map((item) => item.id)).toEqual(["slash:exact", "slash:trail"]);
    expect(groups[1]?.items.map((item) => item.id)).toEqual(["actions:projects", "actions:work"]);
  });

  it("deduplicates ranked items by stable id", () => {
    const items: PaletteItem[] = [
      { id: "slash:/rewind", group: "SLASH COMMANDS", label: "/rewind", search: "", run: () => {} },
      { id: "slash:/rewind", group: "SLASH COMMANDS", label: "Rewind latest", search: "", run: () => {} },
    ];

    expect(rankPalette(items, "rewind").map((item) => item.label)).toEqual(["Rewind latest"]);
  });

  it("drops wide subsequence matches when a strong match exists", () => {
    const items: PaletteItem[] = [
      { id: "strong", group: "Threads", label: "rail", search: "", run: () => {} },
      { id: "wide", group: "Threads", label: "Remote tasks and issues list", search: "", run: () => {} },
      { id: "compact", group: "Threads", label: "r-a-i-l", search: "", run: () => {} },
    ];

    expect(fuzzyRank("Remote tasks and issues list", "rail")).not.toBeNull();
    expect(rankPalette(items, "rail").map((item) => item.id)).toEqual(["strong", "compact"]);
    expect(rankPalette([items[1]!], "rail").map((item) => item.id)).toEqual(["wide"]);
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

  it("shows a compare thread's model in its hint", () => {
    expect(threadPaletteHint({ compare_group: "pair", model: "deepseek-v4.1-flash" }, "Capri")).toBe("deepseek-v4.1-flash");
    expect(threadPaletteHint({ compare_group: null, model: "gemma" }, "Capri")).toBe("Capri");
  });
});
