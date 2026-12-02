import { describe, expect, it, vi } from "vitest";

const saved = vi.hoisted(() => vi.fn());
vi.mock("../../threads/preview", () => ({ savePreviewUrl: saved }));

import { saveActivityPreview } from "./Activity.slot";

describe("activity preview links", () => {
  it("saves under the selected bot name, not a keyed chat name", () => {
    saveActivityPreview({ selectedBot: "real-bot", ui: { thread: "thread-1" } }, "http://localhost:5173");
    expect(saved).toHaveBeenCalledWith("real-bot", "thread-1", "http://localhost:5173");
  });
});
