import { describe, expect, it, vi } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { GitWorkspace } from "../elsewhere/PanelTabs";
import { loadThreadReview } from "./ThreadReview";

describe("thread review", () => {
  it("loads status and the first file diff from git operations", async () => {
    const status = vi.fn().mockResolvedValue({ branch: "work", ahead: 0, files: [{ path: "src/a.ts", status: " M", added: 2, removed: 1 }] });
    const diff = vi.fn().mockResolvedValue({ diff: "+new" });
    const result = await loadThreadReview(status, diff);
    expect(result).toMatchObject({ path: "src/a.ts", diff: "+new" });
    expect(status).toHaveBeenCalledOnce();
    expect(diff).toHaveBeenCalledWith("src/a.ts");
  });

  it("renders git status files and the selected diff in the shared workspace", () => {
    const html = renderToStaticMarkup(createElement(GitWorkspace, {
      status: { branch: "feature", ahead: 0, files: [{ path: "src/components/a.ts", status: " M", added: 2, removed: 1 }] },
      compareUrl: null,
      selectedPath: "src/components/a.ts",
      fileDiff: "+new",
      onSelectFile: () => {},
      onRevert: () => {},
      onCommit: () => {},
      onPush: () => {},
    }));
    expect(html).toContain("<summary>src</summary>");
    expect(html).toContain("<summary>components</summary>");
    expect(html).toContain("src/components/a.ts");
    expect(html).toContain("feature");
    expect(html).toContain("+new");
  });
});
