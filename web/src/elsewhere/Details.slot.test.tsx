import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import DetailsPanel, { shouldNormalizePanelTab } from "./Details.slot";
import { threadKey } from "../threads/types";

const mocks = vi.hoisted(() => ({
  state: {
    supports: (op: string) => op !== "runs.list",
    ui: { thread: null as string | null, panelTab: "details", panelMax: false },
    chats: {} as Record<string, any>,
    elsewhere: { capri: [] },
    routines: { capri: [] },
  },
}));

vi.mock("../state/store", () => ({
  replyChipFor: () => null,
  useStore: () => mocks.state,
}));
vi.mock("../ui", () => ({
  Avatar: () => null,
  CloseIcon: () => null,
  IconButton: () => null,
  SourceIcon: () => null,
}));
vi.mock("../chat/ContextMeter", () => ({ ContextMeter: () => null }));
vi.mock("../needs/NeedsTab", () => ({ NeedsTab: () => null, useNeedsCount: () => 0 }));
vi.mock("../runs/RunsTab", () => ({ RunsTab: () => null }));
vi.mock("./useNow", () => ({ useNow: () => 0 }));
vi.mock("../chat/parts/PanelButton", () => ({ markTabPicked: () => {} }));
vi.mock("./PanelTabs", () => ({
  DiffTab: () => null,
  onPanelRowDoubleClick: () => {},
  onPanelRowPointerDown: () => {},
  PanelMaxButton: () => null,
  usePanelRowSweep: () => {},
  ScheduleTab: () => null,
  TAB_ICON: { details: null },
  TABS: [{ id: "details", label: "Details" }],
  TerminalTab: () => null,
  WorktreesTab: () => null,
}));

describe("Details panel chat context", () => {
  beforeEach(() => {
    mocks.state.ui.thread = "thread-1";
    mocks.state.chats = {
      capri: { model: "main", messages: [], todos: [{ text: "main chat todo", status: "pending" }] },
      [threadKey("capri", "thread-1")]: {
        model: "thread",
        messages: [],
        todos: [{ text: "thread todo", status: "completed" }],
      },
    };
  });

  it("shows the selected thread's todos instead of the bot main chat's todos", () => {
    const markup = renderToStaticMarkup(
      <DetailsPanel
        bot={{
          name: "capri",
          display_name: "Capri",
          is_default: true,
          model: "default",
          provider: "test",
          description: "",
          status: "online",
          running: false,
        }}
        open={true}
        onClose={() => {}}
      />,
    );

    expect(markup).toContain("thread todo");
    expect(markup).not.toContain("main chat todo");
  });

  it("does not normalize a saved unsupported tab while the panel is closed", () => {
    expect(shouldNormalizePanelTab(false, "runs", "details")).toBe(false);
    expect(shouldNormalizePanelTab(true, "runs", "details")).toBe(true);
  });
});
