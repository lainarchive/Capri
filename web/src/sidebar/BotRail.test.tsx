import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { BotRail, railNeedsCount, selectRailBot } from "./BotRail";

const mocks = vi.hoisted(() => ({
  state: { bots: [{ name: "alpha", display_name: "Alpha" }, { name: "beta", display_name: "Beta" }], selectedBot: "alpha", threads: {}, chats: {}, ui: { view: "chat" } },
  select: vi.fn(),
}));
vi.mock("../state/store", () => ({
  useStore: () => ({ ...mocks.state, selectBot: mocks.select, newThread: vi.fn(), openSettings: vi.fn() }),
  selectSidebarBots: (state: typeof mocks.state) => state.bots,
  selectAsks: () => [],
}));
vi.mock("./CodexSidebar", () => ({ CodexSidebar: () => <aside>Selected bot</aside> }));
vi.mock("../ui", () => ({ Avatar: ({ bot }: { bot: string }) => <span>{bot}</span>, PlusIcon: () => "+", GearIcon: () => "⚙" }));

describe("Bot rail", () => {
  it("renders bot avatars and selects a bot", () => {
    const html = renderToStaticMarkup(<BotRail />);
    expect(html).toContain("alpha");
    expect(html).toContain("beta");
    selectRailBot(mocks.select, "beta");
    expect(mocks.select).toHaveBeenCalledWith("beta");
  });

  it("counts needs-you asks for the bot and its threads", () => {
    expect(railNeedsCount(["alpha", "fold:alpha:a", "fold:beta:b"], "alpha", ["fold:alpha:a"])).toBe(2);
  });
});
