import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { CompareView } from "./CompareView";
import { Children, type ReactElement } from "react";
import type { Bot } from "../lib/protocol";
import type { ThreadRow } from "./types";

const mocks = vi.hoisted(() => ({
  keepCompare: vi.fn(),
  state: {
    chats: {},
    models: {},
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
    const tree = CompareView({ bot, rows }) as ReactElement<{ children: ReactElement[] }>;
    const html = renderToStaticMarkup(tree);
    expect(html.match(/data-testid="compare-column"/g)).toHaveLength(2);
    expect(html.match(/data-testid="compare-cost"/g)).toHaveLength(2);
    expect(html).toContain("p1 · m1");
    const columns = Children.toArray(tree.props.children) as ReactElement[];
    const secondColumn = columns[1] as ReactElement<{ children: ReactElement[] }>;
    const header = secondColumn.props.children[0] as ReactElement<{ children: ReactElement[] }>;
    const keep = header.props.children[3] as ReactElement<{ onClick: () => void }>;
    keep.props.onClick();
    expect(mocks.keepCompare).toHaveBeenCalledWith("capri", "b");
  });

  it("uses provider display names and host suffixes in the column headers", () => {
    mocks.state.models = {
      capri: {
        providers: [
          { slug: "p1", name: "Biggie", base_url: "https://api.biggie.example/v1", models: ["m1"] },
          { slug: "p2", name: "Biggie", base_url: "https://biggie-proxy.example/v1", models: ["m2"] },
        ],
      },
    };
    const bot: Bot = { name: "capri", display_name: "Capri", provider: "p", model: "m", description: "", status: "online", running: false, is_default: true };
    const rows: ThreadRow[] = [
      { thread: "a", title: "Compare", cwd: "", started_at: 1, running: false, needs: false, message_count: 1, provider: "p1", model: "m1" },
      { thread: "b", title: "Compare", cwd: "", started_at: 1, running: false, needs: false, message_count: 1, provider: "p2", model: "m2" },
    ];
    const html = renderToStaticMarkup(CompareView({ bot, rows }) as ReactElement);
    expect(html).toContain("Biggie · api.biggie.example · m1");
    expect(html).toContain("Biggie · biggie-proxy.example · m2");
  });
});
