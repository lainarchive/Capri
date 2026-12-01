import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { Chat } from "./Chat";

const mocks = vi.hoisted(() => ({
  state: {
    bots: [{ name: "capri", display_name: "Capri", model: "test/model", provider: "test", description: "", status: "online", running: false }],
    selectedBot: "capri",
    chats: {},
    ui: { thread: null },
    conn: "open",
    slashCommands: async () => [],
  },
  voice: null as { name: string } | null,
}));

vi.mock("../state/store", () => ({
  selectAsks: () => [],
  useStore: () => mocks.state,
}));
vi.mock("./parts/Composer", () => ({
  Composer: (props: { voice?: { name: string } }) => {
    mocks.voice = props.voice ?? null;
    return null;
  },
}));
vi.mock("./parts/Header", () => ({ Header: () => null }));
vi.mock("./parts/Timeline", () => ({ Timeline: () => null }));
vi.mock("./parts/LostTurnBlock", () => ({ LostTurnBlock: () => null }));
vi.mock("../threads/ThreadChat", () => ({ ThreadChat: () => null }));

describe("Chat voice", () => {
  it("provides the selected bot to the composer microphone", () => {
    renderToStaticMarkup(<Chat />);
    expect(mocks.voice).toMatchObject({ name: "capri" });
  });
});
