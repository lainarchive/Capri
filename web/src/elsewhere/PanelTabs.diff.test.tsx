// @vitest-environment happy-dom
import { render, screen } from "@testing-library/react";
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
    render(<GitWorkspace
      status={{ branch: "capri/task", ahead: 0, files: [{ path: "src/main.rs", status: " M", added: 2, removed: 1 }] }}
      compareUrl={null}
      onRevert={vi.fn()}
      onCommit={vi.fn()}
      onPush={vi.fn()}
    />);
    expect(screen.getByTestId("git-workspace-file").textContent).toContain("src/main.rs");
    expect(screen.getByTestId("git-workspace").textContent).toContain("1 file");
  });
});
