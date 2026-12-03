import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { GitWorkspace, ReviewEmptyState, canUndoThreadTurn, gitStatusRefreshToken, preferStoredTurnFiles, shouldWaitForWorktrees, usesGitWorkspace } from "./PanelTabs";

describe("DiffTab worktree loading", () => {
  it("hides Undo Turn for graph node threads", () => {
    expect(canUndoThreadTurn({ graph_node: true })).toBe(false);
    expect(canUndoThreadTurn({ graph_node: false })).toBe(true);
  });

  it("lets a thread diff load when Capri has no worktree list", () => {
    expect(shouldWaitForWorktrees(null, "thread-1")).toBe(false);
  });

  it("waits for worktrees when no chat session can supply a turn diff", () => {
    expect(shouldWaitForWorktrees(null)).toBe(true);
  });

  it("uses live thread Git status in Codex and Rail, but not Omher", () => {
    expect(usesGitWorkspace("codex")).toBe(true);
    expect(usesGitWorkspace("rail")).toBe(true);
    expect(usesGitWorkspace("omher")).toBe(false);
  });

  it("renders the workspace files returned by git.status", () => {
    const html = renderToStaticMarkup(<GitWorkspace
      status={{ branch: "capri/task", ahead: 0, files: [{ path: "src/main.rs", status: " M", added: 2, removed: 1 }] }}
      compareUrl={null}
      onRevert={vi.fn()}
      onCommit={vi.fn()}
      onPush={vi.fn()}
    />);
    expect(html).toContain("data-testid=\"git-workspace-file\"");
    expect(html).toContain("src/main.rs");
    expect(html).toContain("1 file");
    expect(html).toContain("git-status-M");
    expect(html).toContain("+2");
    expect(html).toContain("−1");
  });

  it("renders git.status files in the split Review workspace", () => {
    const html = renderToStaticMarkup(<GitWorkspace
      status={{ branch: "main", ahead: 0, files: [
        { path: "src/components/main.tsx", status: " M", added: 3, removed: 2 },
        { path: "src/other.ts", status: " M", added: 4, removed: 0 },
      ] }}
      compareUrl={null}
      selectedPath="src/components/main.tsx"
      fileDiff={{ path: "src/components/main.tsx", kind: "update", lines: ["@@ -1 +1 @@","-old","+new"], added: 1, removed: 1 }}
      onSelectFile={vi.fn()}
      onRevert={vi.fn()}
      onCommit={vi.fn()}
      onPush={vi.fn()}
      reviewLayout
    />);
    expect(html).toContain("git-review-grid");
    expect(html).toContain("<span>2 files");
    expect(html).not.toContain(">2 2 files");
    expect(html).toContain("<summary>src</summary>");
    expect(html).toContain("<summary>components</summary>");
    expect(html).toContain("main.tsx");
    expect(html).toContain("data-old=\"1\"");
    expect(html).toContain("data-new=\"1\"");
    expect(html).toContain("data-testid=\"review-file-diff\"");
  });

  it("keeps Push enabled when the committed workspace has no changed files", () => {
    const html = renderToStaticMarkup(<GitWorkspace
      status={{ branch: "main", ahead: 1, files: [] }}
      compareUrl={null}
      onRevert={vi.fn()}
      onCommit={vi.fn()}
      onPush={vi.fn()}
    />);
    const push = html.match(/<button[^>]*data-testid="git-push"[^>]*>/)?.[0];
    expect(push).toBeDefined();
    expect(push).not.toContain("disabled");
  });

  it("shows the muted no-turn Review empty state", () => {
    const html = renderToStaticMarkup(<ReviewEmptyState />);
    expect(html).toContain("class=\"pn-empty\"");
    expect(html).not.toContain("pn-empty bad");
    expect(html).toContain("No changes yet");
  });

  it("uses stored checkpoint files when the selected transcript turn is not restored", () => {
    const stored = [{ path: "styles.css", kind: "update" as const, lines: ["+new"], added: 1, removed: 0 }];
    expect(preferStoredTurnFiles([], stored)).toEqual(stored);
    const live = [{ path: "menu.js", kind: "update" as const, lines: ["+live"], added: 1, removed: 0 }];
    expect(preferStoredTurnFiles(live, stored)).toEqual(live);
  });

  it("changes the Git status load key when a turn emits a diff", () => {
    const before = gitStatusRefreshToken({ turn: { id: "turn-1", steps: [] }, lastTurn: null });
    const after = gitStatusRefreshToken({ turn: { id: "turn-1", steps: [{ diff: [{ path: "src/main.rs" }] }] }, lastTurn: null });
    expect(after).not.toBe(before);
    expect(gitStatusRefreshToken({ turn: null, lastTurn: { id: "turn-1" } })).not.toBe(before);
  });
});
