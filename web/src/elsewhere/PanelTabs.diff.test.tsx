import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { GitWorkspace, shouldWaitForWorktrees } from "./PanelTabs";

describe("DiffTab worktree loading", () => {
  it("lets a thread diff load when Capri has no worktree list", () => {
    expect(shouldWaitForWorktrees(null, "thread-1")).toBe(false);
  });

  it("waits for worktrees when no chat session can supply a turn diff", () => {
    expect(shouldWaitForWorktrees(null)).toBe(true);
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
  });
});
