import { describe, expect, it } from "vitest";
import { applyLookAttributes } from "./theme";
import type { Look } from "../state/store";

describe("layout persistence surface", () => {
  it("writes the selected layout to the root dataset", () => {
    const root = { dataset: {} as DOMStringMap };
    const look: Look = { palette: "tahoe", bubbles: "soft", text: "small", layout: "rail", missionControl: true, reviewMode: true, commandPalette: true, background: "default", reduceTransparency: null };
    applyLookAttributes(root, look);
    expect(root.dataset.layout).toBe("rail");
  });
});
