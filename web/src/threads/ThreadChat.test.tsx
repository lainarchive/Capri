import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { ThreadChat } from "./ThreadChat";

const mocks = vi.hoisted(() => ({
  state: {
    threads: { capri: [{ thread: "thread-1", title: "Build thread" }] },
    chats: {},
    conn: "open",
    ui: { look: { layout: "omher" } },
  },
}));

vi.mock("../state/store", () => ({ selectAsks: () => [], useStore: () => mocks.state }));
vi.mock("../chat/ContextMeter", () => ({
  ContextMeter: ({ bot, compact }: { bot: { name: string }; compact?: boolean }) => (
    <span data-testid="context-meter" data-bot={bot.name} data-compact={compact} />
  ),
}));
vi.mock("../chat/parts/Timeline", () => ({ Timeline: () => null }));
vi.mock("../chat/parts/Composer", () => ({ Composer: () => null }));
vi.mock("../chat/parts/LostTurnBlock", () => ({ LostTurnBlock: () => null }));
vi.mock("../ui", () => ({ Avatar: () => null }));
vi.mock("./ThreadTree", () => ({ rowStatus: () => "done" }));
vi.mock("./StatusGlyph", () => ({ StatusGlyph: () => null }));

describe("ThreadChat context meter", () => {
  it("shows the current thread's compact meter in its header", () => {
    const markup = renderToStaticMarkup(
      <ThreadChat
        bot={{
          name: "capri",
          display_name: "Capri",
          is_default: true,
          model: "test/model",
          provider: "test",
          description: "",
          status: "online",
          running: false,
        }}
        thread="thread-1"
      />,
    );

    expect(markup).toContain('data-testid="context-meter"');
    expect(markup).toContain('data-bot="capri"');
    expect(markup).toContain('data-compact="true"');
  });
});
