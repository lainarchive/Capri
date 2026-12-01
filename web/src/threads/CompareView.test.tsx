// @vitest-environment happy-dom
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { CompareView } from "./CompareView";
import type { Bot } from "../lib/protocol";
import type { ThreadRow } from "./types";

const mocks = vi.hoisted(() => ({
  keepCompare: vi.fn(),
  state: {
    chats: {},
    ui: { thread: "a" },
  },
}));

vi.mock("../state/store", () => ({ useStore: () => ({ ...mocks.state, keepCompare: mocks.keepCompare }) }));
vi.mock("../chat/ContextMeter", () => ({ ContextMeter: () => <span data-testid="compare-cost" /> }));
vi.mock("./ThreadChat", () => ({ ThreadChat: ({ thread }: { thread: string }) => <div data-testid={`thread-${thread}`} /> }));

describe("CompareView", () => {
  it("renders two side-by-side chats and keeps the selected thread", () => {
    const bot: Bot = { name: "capri", display_name: "Capri", provider: "p", model: "m", description: "", status: "online", running: false, is_default: true };
    const rows: ThreadRow[] = [
      { thread: "a", title: "Compare", cwd: "", started_at: 1, running: false, needs: false, message_count: 1, provider: "p1", model: "m1" },
      { thread: "b", title: "Compare", cwd: "", started_at: 1, running: false, needs: false, message_count: 1, provider: "p2", model: "m2" },
    ];
    render(<CompareView bot={bot} rows={rows} />);
    expect(screen.getAllByTestId("compare-column")).toHaveLength(2);
    expect(screen.getAllByTestId("compare-cost")).toHaveLength(2);
    expect(screen.getByText("p1 · m1")).toBeTruthy();
    fireEvent.click(screen.getByTestId("compare-keep-b"));
    expect(mocks.keepCompare).toHaveBeenCalledWith("capri", "b");
  });
});
