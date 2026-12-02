import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { ThreadAccess } from "./ThreadAccess";

const mocks = vi.hoisted(() => ({
  state: {
    chats: {},
    threads: { capri: [{ thread: "thread-1", autonomy: "medium", auto_approve: false }] },
    setThreadAutoApprove: vi.fn(),
    setThreadAutonomy: vi.fn(),
  },
}));

vi.mock("../../state/store", () => ({ useStore: () => mocks.state }));
vi.mock("../../lib/capriApi", () => ({ capriApi: vi.fn(() => Promise.resolve({ enabled: false })) }));

describe("thread autonomy", () => {
  it("offers the four levels and explains CLI permission ownership", () => {
    const markup = renderToStaticMarkup(<ThreadAccess bot="capri" thread="thread-1" />);
    expect(markup).toContain('aria-label="Access"');
    expect(markup).toContain("Off");
    expect(markup).toContain("Low");
    expect(markup).toContain("Medium");
    expect(markup).toContain("High");
    expect(markup).toContain('title="Allow writes and safe commands; ask before risky commands and mutating tools."');
    expect(markup).toContain("CLI agents (Claude Code, Codex, …) keep their own permission settings.");
    expect(markup).toContain('aria-pressed="true"');
  });
});
