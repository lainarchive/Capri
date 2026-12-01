import { describe, expect, it } from "vitest";
import { isLiveThread, missionThreads, openMissionThread } from "./MissionControl";
import type { ThreadRow } from "../threads/types";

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
});
