import { describe, expect, it } from "vitest";
import { goalScriptsProjectPath } from "./GoalSheet";

describe("goalScriptsProjectPath", () => {
  it("uses the worktree repository key before the thread project directory", () => {
    expect(goalScriptsProjectPath({
      project_dir: "/worktrees/feature",
      worktree: { repo: "/repo" },
    })).toBe("/repo");
  });

  it("falls back to the thread project directory", () => {
    expect(goalScriptsProjectPath({ project_dir: "/project", worktree: null })).toBe("/project");
    expect(goalScriptsProjectPath({ project_dir: null, worktree: null })).toBeUndefined();
  });
});
