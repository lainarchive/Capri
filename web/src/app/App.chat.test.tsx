import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";

const mocks = vi.hoisted(() => {
  const state = {
    ui: {
      theme: "dark",
      look: { palette: "tahoe", bubbles: "soft", text: "small", layout: "omher" },
      lang: "en",
      view: "chat",
      thread: null,
      panelOpen: false,
      panelMax: false,
      panelTab: "details",
      session: null,
    },
    bots: [{ name: "capri", display_name: "Capri", model: "test/model", provider: "test", description: "", status: "online", running: false }],
    selectedBot: "capri" as string | null,
  };
  const store = { getState: () => state, actions: { setPanelMax: () => {}, selectBot: () => {} } };
  return { state, store };
});

vi.mock("../state/store", () => ({
  getStore: () => mocks.store,
  useStore: () => mocks.state,
}));
vi.mock("../features", () => ({ slots: { detailsPanel: () => "BOT_DETAILS_SLOT" } }));
vi.mock("../chat/Chat", () => ({ Chat: () => "CAPRI_CHAT" }));
vi.mock("../sidebar/Sidebar", () => ({ Sidebar: () => "SIDEBAR" }));
vi.mock("../sidebar/CodexSidebar", () => ({ CodexSidebar: () => "CODEX_SIDEBAR" }));
vi.mock("./theme", () => ({ useLookAttributes: () => {}, useBackground: () => {}, useThemeAttribute: () => {} }));
vi.mock("./shortcuts", () => ({ useShortcuts: () => {} }));
vi.mock("./badge", () => ({ useAsksBadge: () => {} }));
vi.mock("../lib/power", () => ({ startPower: async () => {} }));
vi.mock("../terminal/state", () => ({ setTerminalCwd: () => {}, useTermPanel: () => ({ mounted: false }) }));
vi.mock("../sessions/SessionsSection", () => ({ openNewChatMenu: () => {} }));
vi.mock("./DetailsFallback", () => ({ DetailsFallback: () => "BOT_DETAILS" }));
vi.mock("./PanelResizer", () => ({ PanelResizer: () => null }));
vi.mock("../sessions/term/TermMenu", () => ({ TermMenu: () => null }));
vi.mock("./RestorePicker", () => ({ RestorePicker: () => null }));
vi.mock("./SettingsView", () => ({ SettingsView: () => null }));

describe("App chat route", () => {
  beforeEach(() => {
    mocks.state.bots = [{ name: "capri", display_name: "Capri", model: "test/model", provider: "test", description: "", status: "online", running: false }];
    mocks.state.selectedBot = "capri";
    mocks.state.ui.panelOpen = false;
  });

  it("renders the selected bot chat in the main pane", () => {
    expect(renderToStaticMarkup(<App />)).toContain("CAPRI_CHAT");
  });

  it("selects the Codex sidebar only when that layout is enabled", () => {
    mocks.state.ui.look.layout = "codex";
    expect(renderToStaticMarkup(<App />)).toContain("CODEX_SIDEBAR");
    mocks.state.ui.look.layout = "omher";
    expect(renderToStaticMarkup(<App />)).toContain("SIDEBAR");
  });

  it("offers one New chat action when no bot is selected", () => {
    mocks.state.bots = [];
    mocks.state.selectedBot = null;
    const markup = renderToStaticMarkup(<App />);
    expect(markup).toContain('data-testid="agent-start"');
    expect(markup).toContain('aria-label="Threads"');
    expect(markup.match(/>New chat<\/button>/g)).toHaveLength(1);
  });

  it("shows the bot Details panel when opened from chat", () => {
    mocks.state.ui.panelOpen = true;
    const markup = renderToStaticMarkup(<App />);
    expect(markup).toContain('aria-hidden="false"');
    expect(markup).toContain("BOT_DETAILS_SLOT");
  });

  it("opens the global local-plugin manager from its route", () => {
    mocks.state.ui.view = "plugins";
    const markup = renderToStaticMarkup(<App />);
    expect(markup).toContain('data-testid="plugins-page"');
    expect(markup).toContain("Add plugin");
    mocks.state.ui.view = "chat";
  });
});
