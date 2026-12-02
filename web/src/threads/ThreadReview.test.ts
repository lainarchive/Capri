import { describe, expect, it, vi } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { GitWorkspace } from "../elsewhere/PanelTabs";
import { DiffView } from "../chat/activity/Work";
import { loadThreadReview, parseReviewDiff, scriptsProjectPath } from "./ThreadReview";

describe("thread review", () => {
  it("uses the repository path for worktree scripts and falls back to the thread cwd", () => {
    expect(scriptsProjectPath({ cwd: "/repo/worktree" })).toBe("/repo/worktree");
    expect(scriptsProjectPath({
      cwd: "/repo/worktree",
      worktree: { repo: "/repo", branch: "feature", path: "/repo/worktree", base: "abc" },
    })).toBe("/repo");
    expect(scriptsProjectPath(undefined)).toBeUndefined();
  });

  it("loads status and the first file diff from git operations", async () => {
    const status = vi.fn().mockResolvedValue({ branch: "work", ahead: 0, files: [{ path: "src/a.ts", status: " M", added: 2, removed: 1 }] });
    const diff = vi.fn().mockResolvedValue({ diff: "+new" });
    const result = await loadThreadReview(status, diff);
    expect(result).toMatchObject({ path: "src/a.ts", diff: { path: "src/a.ts", lines: ["+new"] } });
    expect(status).toHaveBeenCalledOnce();
    expect(diff).toHaveBeenCalledWith("src/a.ts");
  });

  it("renders git status files and the selected diff in the shared workspace", () => {
    const html = renderToStaticMarkup(createElement(GitWorkspace, {
      status: { branch: "feature", ahead: 0, files: [
        { path: "src/components/a.ts", status: " M", added: 2, removed: 1 },
        { path: "public/index.html", status: " M", added: 1, removed: 0 },
      ] },
      compareUrl: null,
      selectedPath: "src/components/a.ts",
      fileDiff: { path: "src/components/a.ts", kind: "update", lines: ["@@ -1 +1 @@", "-old", "+new"], added: 1, removed: 1 },
      onSelectFile: () => {},
      onPreviewFile: () => {},
      onRevert: () => {},
      onCommit: () => {},
      onPush: () => {},
    }));
    expect(html).toContain("<summary>src</summary>");
    expect(html).toContain("<summary>components</summary>");
    expect(html).toContain("src/components/a.ts");
    expect(html).toContain("feature");
    expect(html).toContain("data-testid=\"changed-file-preview\"");
    expect(html).toContain("data-kind=\"add\"");
    expect(html).toContain("data-old=\"1\"");
    expect(html).toContain("data-new=\"1\"");
  });

  it("drops Git headers and retains hunks for the shared numbered diff renderer", () => {
    const diff = parseReviewDiff("src/a.ts", [
      "diff --git a/src/a.ts b/src/a.ts",
      "index 123..456 100644",
      "--- a/src/a.ts",
      "+++ b/src/a.ts",
      "@@ -2,2 +2,3 @@",
      " context",
      "-old",
      "+new",
      "+extra",
    ].join("\n"), " M", 2, 1);
    expect(diff.lines).toEqual(["@@ -2,2 +2,3 @@", " context", "-old", "+new", "+extra"]);
    const html = renderToStaticMarkup(createElement(DiffView, { files: [diff], onPreview: () => {} }));
    expect(html).not.toContain("diff --git");
    expect(html).toContain("data-old=\"2\"");
    expect(html).toContain("data-new=\"2\"");
    expect(html).toContain("data-testid=\"diff-preview\"");
  });

  it("opens old and new line comment controls only when a callback is supplied", () => {
    const file = { path: "src/a.ts", kind: "update" as const, lines: ["@@ -1 +1 @@", "-old", "+new"], added: 1, removed: 1 };
    const withComments = renderToStaticMarkup(createElement(DiffView, { files: [file], onComment: () => {} }));
    const withoutComments = renderToStaticMarkup(createElement(DiffView, { files: [file] }));
    expect(withComments).toContain('aria-label="Comment on old line 1"');
    expect(withComments).toContain('aria-label="Comment on new line 1"');
    expect(withoutComments).not.toContain("Comment on old line");
  });
});
