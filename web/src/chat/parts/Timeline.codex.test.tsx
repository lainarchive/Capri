import { beforeEach, describe, expect, it, vi } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import type { Bot } from "../../lib/protocol";
import { slots } from "../../features";
import Activity from "../activity/Activity.slot";
import { CardFallback } from "./fallbacks";
import { ChangedFilesCard, Timeline } from "./Timeline";
import type { ApprovalItem, Turn } from "../../state/store";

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
