import { describe, expect, it } from "vitest";
import { parseDagCommand, parseGoalCommand } from "./goal";
import { renderToStaticMarkup } from "react-dom/server";
import { ThreadGoalBanner } from "./ThreadGoalBanner";
import { initialState, reduce, type Action } from "../state/store";
import type { ThreadGoal } from "../lib/protocol";
import { threadKey } from "./types";

const goal: ThreadGoal = {
  objective: "Ship the landing page",
  check: "npm test",
  max_turns: 20,
  turns: 3,
  status: "active",
  last_check: "tests failed",
};

describe("parseGoalCommand", () => {
  it("opens a goal from /goal and keeps its objective", () => {
    expect(parseGoalCommand("/goal Ship the landing page")).toBe("Ship the landing page");
  });

  it("does not consume other slash commands", () => {
    expect(parseGoalCommand("/plan Ship the landing page")).toBeNull();
  });

  it("updates the thread banner from a post-turn goal event", () => {
    const state = reduce(initialState(), {
      type: "event",
      ev: { event: "thread.goal", bot: "kami", session: "thread-1", goal },
      now: 1,
    } as Action);
    expect(state.chats[threadKey("kami", "thread-1")]?.goal).toEqual(goal);
  });

  it("renders the active turn count, last check, and stop action", () => {
    const html = renderToStaticMarkup(<ThreadGoalBanner goal={goal} onStop={() => {}} />);
    expect(html).toContain("turn 3/20");
    expect(html).toContain("tests failed");
    expect(html).toContain("Stop goal");
  });
});

describe("parseDagCommand", () => {
  it("parses a task graph goal", () => {
    expect(parseDagCommand("/dag Ship the landing page")).toBe("Ship the landing page");
    expect(parseDagCommand("/DAG Fix it\nwith tests")).toBe("Fix it\nwith tests");
  });

  it("does not consume other slash commands or an empty goal", () => {
    expect(parseDagCommand("/dagger Build an app")).toBeNull();
    expect(parseDagCommand("/goal Build an app")).toBeNull();
    expect(parseDagCommand("/dag")).toBeNull();
  });
});
