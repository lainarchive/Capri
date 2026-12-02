import { beforeEach, describe, expect, it, vi } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import type { Bot } from "../../lib/protocol";
import { slots } from "../../features";
import Activity from "../activity/Activity.slot";
import { CardFallback } from "./fallbacks";
import { ChangedFilesCard, Timeline } from "./Timeline";
import { initialState, reduce, type ApprovalItem, type Turn } from "../../state/store";

const fixture = vi.hoisted(() => ({ store: {} as any, timeline: [] as any[] }));
vi.mock("../../state/store", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../state/store")>();
  return { ...actual, useStore: () => fixture.store, selectTimeline: () => fixture.timeline };
});

describe("Codex changed-file activity", () => {
  beforeEach(() => {
    fixture.store = {
      ui: { look: { layout: "codex" } },
      chats: { kami: { items: [], turn: null } },
      setPanelTab: vi.fn(),
    };
  });

  it("renders aggregate and per-file changed counts", () => {
    const turn = {
      id: "turn-1",
      startedAt: 1,
      endedAt: 2,
      outcome: "done",
      status: "",
      steps: [{
        id: "write-1",
        name: "write_file",
        detail: "src/main.ts",
        startedAt: 1,
        endedAt: 2,
        ok: true,
        diff: [{ path: "src/main.ts", kind: "update", lines: ["-old", "+new", "+extra"], added: 2, removed: 1 }],
      }],
      skills: [],
      streaming: "",
    } as Turn;
    const html = renderToStaticMarkup(createElement(ChangedFilesCard, { turn }));
    expect(html).toContain("Changed 1 file");
    expect(html).toContain("+2");
    expect(html).toContain("−1");
    expect(html).toContain("main.ts");
  });

  it("shows restored turn diffs only under the answer from that turn", () => {
    const state = reduce(initialState(), {
      type: "chat.opened",
      bot: "kami",
      now: 20_000,
      res: {
        session_id: "thread-1",
        running: false,
        model: "m",
        provider: "p",
        reasoning: "",
        messages: [
          { id: "u1", role: "user", text: "Change the page", ts: 10 },
          {
            id: "a1",
            role: "assistant",
            text: "Changed the page.",
            ts: 20,
            tools: [{ id: "write-1", name: "write_file", args: { path: "src/page.tsx" }, ok: true, output: "" }],
            turn_diffs: [{ path: "src/page.tsx", kind: "update", lines: ["-old", "+new"], added: 1, removed: 1 }],
          },
          { id: "u2", role: "user", text: "Thanks", ts: 30 },
          { id: "a2", role: "assistant", text: "You're welcome.", ts: 40 },
        ],
      },
    });
    fixture.store = {
      ...state,
      ui: { ...state.ui, look: { ...state.ui.look, layout: "codex" } },
      setPanelTab: vi.fn(),
    };
    fixture.timeline = state.chats.kami!.items;

    const html = renderToStaticMarkup(createElement(Timeline, { bot: { name: "kami", display_name: "Kami" } as Bot }));
    const card = html.indexOf('data-testid="changed-files-card"');

    expect((html.match(/data-testid="changed-files-card"/g) ?? [])).toHaveLength(1);
    expect(html.indexOf("Changed the page.")).toBeLessThan(card);
    expect(card).toBeLessThan(html.indexOf("You're welcome."));
  });

  it("keeps an approval card visible alongside a folded activity summary", () => {
    slots.activity = Activity;
    slots.cards = CardFallback;
    const activity = {
      kind: "activity",
      id: "turn-1",
      ts: 1,
      turn: {
        id: "turn-1",
        startedAt: 1,
        endedAt: 2,
        outcome: "done",
        status: "",
        steps: [{ id: "read-1", name: "read_file", detail: "src/main.ts", startedAt: 1, endedAt: 2, ok: true }],
        skills: [],
        streaming: "",
      },
    };
    const approval = {
      kind: "approval",
      id: "approval-1",
      request_id: "request-1",
      ts: 2,
      title: "Run the test command?",
      command: "npm test",
      choices: ["once", "deny"],
    } as ApprovalItem;
    fixture.timeline = [activity, approval];
    fixture.store.chats.kami.items = fixture.timeline;
    const html = renderToStaticMarkup(createElement(Timeline, { bot: { name: "kami", display_name: "Kami" } as Bot }));
    expect(html).toContain("data-testid=\"codex-activity-summary\"");
    expect(html).toContain("data-testid=\"card-fallback\"");
    expect(html).toContain("Run the test command?");
  });
});
