import { describe, expect, it } from "vitest";
import { isLiveThread, missionStatus, missionThreads, missionTokenLabel, openMissionThread } from "./MissionControl";
import type { ThreadRow } from "../threads/types";
import { initialState, reduce } from "../state/store";

describe("Mission Control filtering", () => {
  it("includes running, needs-you, and recently updated threads", () => {
    const now = 2_000_000_000_000;
    expect(isLiveThread({ running: true }, false, now)).toBe(true);
    expect(isLiveThread({ last: 0 }, true, now)).toBe(true);
    expect(isLiveThread({ last: now / 1000 - 60 }, false, now)).toBe(true);
    expect(isLiveThread({ last: now / 1000 - 90_000 }, false, now)).toBe(false);
  });

  it("lists threads from every bot and opens the selected thread", () => {
    const bots = [{ name: "one" }, { name: "two" }] as ReturnType<typeof import("../state/store").useStore>["bots"];
    const make = (thread: string): ThreadRow => ({ thread, title: thread, cwd: "", running: false, last: 2_000_000_000, started_at: 2_000_000_000, needs: false, message_count: 0 });
    const threads: Record<string, ThreadRow[]> = { one: [make("a")], two: [make("b")] };
    const rows = missionThreads(bots, threads, "all", () => false);
    expect(rows.map(({ bot, row }) => `${bot.name}:${row.thread}`)).toEqual(["one:a", "two:b"]);
    const open = (bot: string, thread: string) => `${bot}:${thread}`;
    expect(openMissionThread(open, rows[1]!.bot.name, rows[1]!.row.thread)).toBe("two:b");
  });

  it("labels the four thread states and formats token counts", () => {
    expect(missionStatus("running").label).toBe("Running");
    expect(missionStatus("needs_you").label).toBe("Needs you");
    expect(missionStatus("failed").label).toBe("Error");
    expect(missionStatus("idle").label).toBe("Idle");
    expect(missionTokenLabel(4_250)).toBe("4.3k");
  });

  it("closes Details for Mission Control and restores its prior state on exit", () => {
    const panel = reduce(initialState(), { type: "ui.panel", open: true });
    const mission = reduce(panel, { type: "ui.mission" });
    expect(mission.ui.view).toBe("mission");
    expect(mission.ui.panelOpen).toBe(false);
    const restored = reduce({ ...mission, ui: { ...mission.ui, view: "chat" } }, { type: "ui.mission.restore" });
    expect(restored.ui.panelOpen).toBe(true);
    expect(restored.ui.missionPanelOpen).toBeNull();
  });

  it("keeps the open, maximized panel state when Mission Control is opened repeatedly", () => {
    const panel = reduce(initialState(), { type: "ui.panelMax", open: true, tab: "diff" });
    const mission = reduce(panel, { type: "ui.mission" });
    expect(reduce(mission, { type: "ui.mission" })).toEqual(mission);
    const restored = reduce({ ...mission, ui: { ...mission.ui, view: "chat" } }, { type: "ui.mission.restore" });
    expect(restored.ui.panelOpen).toBe(true);
    expect(restored.ui.panelMax).toBe(true);
    expect(restored.ui.panelTab).toBe("diff");
  });
});
