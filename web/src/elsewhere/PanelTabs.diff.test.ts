import { describe, expect, it } from "vitest";
import { shouldWaitForWorktrees } from "./PanelTabs";

describe("DiffTab worktree loading", () => {
  it("lets a thread diff load when Capri has no worktree list", () => {
    expect(shouldWaitForWorktrees(null, "thread-1")).toBe(false);
  });

  it("waits for worktrees when no chat session can supply a turn diff", () => {
    expect(shouldWaitForWorktrees(null)).toBe(true);
  });
});
