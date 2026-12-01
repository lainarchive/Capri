import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { ThreadAccess } from "./ThreadAccess";

const mocks = vi.hoisted(() => ({
  state: {
    chats: {},
    threads: { capri: [{ thread: "thread-1", auto_approve: false }] },
    setThreadAutoApprove: vi.fn(),
  },
}));

vi.mock("../../state/store", () => ({ useStore: () => mocks.state }));

describe("Codex thread Access", () => {
  it("offers Ask first and Full access with the current choice selected", () => {
    const markup = renderToStaticMarkup(<ThreadAccess bot="capri" thread="thread-1" />);
    expect(markup).toContain('aria-label="Access"');
    expect(markup).toContain('aria-pressed="true"');
    expect(markup).toContain("Ask first");
    expect(markup).toContain("Full access");
  });
});
