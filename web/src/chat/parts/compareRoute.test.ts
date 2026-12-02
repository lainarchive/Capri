import { describe, expect, it } from "vitest";
import { compareRouteFor } from "./compareRoute";

describe("compare route", () => {
  it("uses the open thread route rather than its bot's main chat", () => {
    const route = compareRouteFor(
      "fold:bot:thread",
      {
        bot: { provider: "main-provider", model: "main-model" },
        "fold:bot:thread": { provider: "thread-provider", model: "thread-model" },
      },
      { current: { provider: "selected-provider", model: "selected-model" } },
      { provider: "bot-provider", model: "bot-model" },
    );
    expect(route).toEqual({ provider: "thread-provider", model: "thread-model" });
  });
});
