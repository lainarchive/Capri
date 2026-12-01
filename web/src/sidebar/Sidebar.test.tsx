import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { Sidebar } from "./Sidebar";

const state = vi.hoisted(() => ({
  ui: { view: "chat", pinned: [], thread: null, settingsPage: "general" },
  bots: [{ name: "capri", display_name: "Capri", status: "online" }],
  selectedBot: "capri",
  threads: {},
  chats: {},
  unread: {},
  automations: [],
  moveBot: () => {},
  pinBot: () => {},
  selectBot: () => {},
  newThread: () => {},
    listBot: () => {},
    openSettings: () => {},
    closeSettings: () => {},
    openApps: () => {},
    openAutomations: () => {},
    openPlugins: () => {},
}));

vi.mock("../state/store", () => ({
  selectAsks: () => [],
  selectSidebarBots: () => state.bots,
  useStore: () => state,
}));
vi.mock("../sessions/SessionsSection", () => ({ openNewSessionMenu: () => {}, SessionList: () => null, SessionsHeader: () => null }));
vi.mock("../ui", () => ({
  CalendarIcon: () => null,
  GearIcon: () => null,
  GridIcon: () => null,
  IconButton: () => null,
  PlugIcon: () => null,
  PlusIcon: () => null,
  SearchIcon: () => null,
}));
vi.mock("./BotRow", () => ({ BotRow: ({ bot }: { bot: { display_name: string } }) => bot.display_name, threadsLatest: () => null }));
vi.mock("./useRowDrag", () => ({ useRowDrag: () => ({ row: () => null }) }));
vi.mock("./Usage", () => ({ Usage: () => null }));
vi.mock("../sessions/SessionBackgroundMenu", () => ({ SessionBackgroundMenu: () => null }));
vi.mock("../sessions/entry", () => ({ SESSIONS_ENTRY: false }));
vi.mock("./Needs", () => ({ NeedsStrip: () => null }));
vi.mock("./UpdateButton", () => ({ UpdateButton: () => null }));
vi.mock("../threads/ThreadTree", () => ({ hiddenThreadUnread: () => 0, ThreadTree: () => null }));
vi.mock("./Dock", () => ({ Dock: () => null }));
vi.mock("./dockState", () => ({ useBotsAbove: () => [] }));
vi.mock("./revealBot", () => ({ revealBotTop: () => {}, revealPending: () => false, wholeTopOf: () => 0 }));
vi.mock("./edgeFade", () => ({ useEdgeFade: () => null }));
vi.mock("./SideSplit", () => ({ SplitDivider: () => null, useSideSplit: () => ({ share: null, bots: undefined, terms: undefined }) }));
vi.mock("./SidebarResizer", () => ({ SidebarResizer: () => null }));
vi.mock("./autoSplit", () => ({ useAutoSplit: () => {} }));
vi.mock("./DiskChip", () => ({ DiskChip: () => null }));
vi.mock("./CpuChip", () => ({ CpuChip: () => null }));

describe("Sidebar bot list", () => {
  it("shows the listed Capri bot instead of hiding the bot section", () => {
    const html = renderToStaticMarkup(<Sidebar />);
    const section = html.match(/<section[^>]*data-testid="side-bots"[^>]*>/)?.[0];
    expect(section).toBeTruthy();
    expect(section).not.toContain("hidden");
    expect(html).toContain("Capri");
    expect(html).toContain('data-testid="nav-apps"');
    expect(html).toContain('data-testid="nav-automations"');
    expect(html).toContain('data-testid="nav-plugins"');
  });
});
