import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Sidebar } from "./Sidebar";
import { CodexSidebar, filterCodexThreads } from "./CodexSidebar";
import type { ThreadRow } from "../threads/types";

const state = vi.hoisted(() => ({
  ui: { view: "chat", pinned: [], thread: null, settingsPage: "general", look: { layout: "omher" } },
  bots: [{ name: "capri", display_name: "Capri", status: "online" }],
  selectedBot: "capri",
  threads: {},
  chats: {} as Record<string, { lastTurn?: { outcome?: string } }>,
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
  Avatar: ({ bot }: { bot: string }) => <span>{bot}</span>,
  CalendarIcon: () => null,
  GearIcon: () => null,
  GridIcon: () => null,
  IconButton: () => null,
  PlugIcon: () => null,
  PlusIcon: () => null,
  SearchIcon: () => null,
  TerminalIcon: () => null,
}));
vi.mock("../team/TeamSidebarSection", () => ({
  TeamSidebarSection: () => <section data-testid="team-sidebar">Team</section>,
}));
vi.mock("./BotRow", () => ({ BotRow: ({ bot }: { bot: { display_name: string } }) => bot.display_name, threadsLatest: () => null }));
vi.mock("./useRowDrag", () => ({ useRowDrag: () => ({ row: () => null }) }));
vi.mock("./Usage", () => ({ Usage: () => null }));
vi.mock("../sessions/SessionBackgroundMenu", () => ({ SessionBackgroundMenu: () => null }));
vi.mock("../sessions/entry", () => ({ SESSIONS_ENTRY: false }));
vi.mock("./Needs", () => ({ NeedsStrip: () => null }));
vi.mock("./UpdateButton", () => ({ UpdateButton: () => null }));
vi.mock("../threads/ThreadTree", () => ({
  hiddenThreadUnread: () => 0,
  ThreadTree: () => null,
  rowStatus: (s: typeof state, bot: string, row: { thread: string; running: boolean; needs: boolean }) =>
    row.running ? "running" : row.needs ? "needs_you" : s.chats[`fold:${bot}:${row.thread}`]?.lastTurn?.outcome === "error" ? "failed" : "idle",
}));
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
  beforeEach(() => {
    state.ui.look.layout = "omher";
    state.threads = {};
    state.chats = {};
  });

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

  it("groups Codex threads by project and keeps folderless chats separate", () => {
    state.ui.look.layout = "codex";
    state.threads = {
      capri: [
        { thread: "project-thread", title: "Project task", cwd: "/home/you/code/relay", started_at: 10, last: 20, running: true, needs: false, message_count: 1 },
        { thread: "approval-thread", title: "Waiting on approval", cwd: "/home/you/code/relay", started_at: 15, last: 18, running: false, needs: true, message_count: 1 },
        { thread: "error-thread", title: "Failed task", cwd: "/home/you/code/relay", started_at: 8, last: 9, running: false, needs: false, message_count: 1 },
        { thread: "loose-thread", title: "Loose chat", cwd: "", started_at: 5, last: 5, running: false, needs: false, message_count: 1 },
      ],
    } as never;
    state.chats = { "fold:capri:error-thread": { lastTurn: { outcome: "error" } } } as never;

    const html = renderToStaticMarkup(<CodexSidebar />);

    expect(html).toContain('data-testid="codex-sidebar"');
    expect(html).toContain('title="/home/you/code/relay"');
    expect(html).toContain("relay");
    expect(html).toContain("Chats");
    expect(html).toContain("Loose chat");
    expect(html.indexOf('data-testid="codex-thread-project-thread"')).toBeLessThan(
      html.indexOf('data-testid="codex-thread-approval-thread"'),
    );
    expect(html.indexOf('data-testid="codex-thread-approval-thread"')).toBeLessThan(
      html.indexOf('data-testid="codex-thread-error-thread"'),
    );
    expect(html).toContain('data-testid="codex-status-dot"');
    expect(html).toContain('data-state="running"');
    expect(html).toContain('data-state="needs-you"');
    expect(html).toContain('data-state="error"');
  });

  it.each([
    ["Codex", false],
    ["Rail", true],
  ])("renders Team in the %s thread sidebar", (_layout, rail) => {
    const html = renderToStaticMarkup(<CodexSidebar rail={rail} />);
    expect(html).toContain('data-testid="team-sidebar"');
  });

  it("filters Codex threads by title and keeps a matching child's parent", () => {
    const rows = [
      { thread: "parent", title: "Parent topic", cwd: "/project", started_at: 1, last: 2, running: false, needs: false, message_count: 1 },
      { thread: "child", title: "Deploy report", cwd: "/project", started_at: 2, last: 3, running: false, needs: false, message_count: 1, parent_thread_id: "parent" },
      { thread: "other", title: "Unrelated", cwd: "", started_at: 1, last: 1, running: false, needs: false, message_count: 1 },
    ] as ThreadRow[];

    expect(filterCodexThreads(rows, "deploy").map((row) => row.thread)).toEqual(["parent", "child"]);
  });

  it("shows worktree comparison threads as one row under their shared repository", () => {
    state.ui.look.layout = "codex";
    state.threads = {
      capri: [
        {
          thread: "compare-a",
          title: "Compare task",
          cwd: "/data/worktrees/compare-a",
          started_at: 10,
          running: false,
          needs: false,
          message_count: 1,
          compare_group: "compare-group",
          worktree: { repo: "/home/you/code/relay", branch: "capri/compare-a", path: "/data/worktrees/compare-a", base: "abc" },
        },
        {
          thread: "compare-b",
          title: "Compare task",
          cwd: "/data/worktrees/compare-b",
          started_at: 11,
          running: false,
          needs: false,
          message_count: 1,
          compare_group: "compare-group",
          worktree: { repo: "/home/you/code/relay", branch: "capri/compare-b", path: "/data/worktrees/compare-b", base: "abc" },
        },
      ],
    } as never;

    const html = renderToStaticMarkup(<CodexSidebar />);

    expect(html).toContain('title="/home/you/code/relay"');
    expect(html.match(/data-testid="codex-thread-compare-[ab]"/g)).toHaveLength(1);
    expect(html).toContain("2 models");
  });
});
