import { describe, expect, it } from "vitest";
import { applyReducedTransparencyAttribute, resolveReducedTransparency } from "./theme";

describe("reduced transparency preference", () => {
  it("follows the system unless the person has chosen an override", () => {
    expect(resolveReducedTransparency(null, false)).toBe(false);
    expect(resolveReducedTransparency(null, true)).toBe(true);
    expect(resolveReducedTransparency(false, true)).toBe(false);
    expect(resolveReducedTransparency(true, false)).toBe(true);
  });

  it("sets one root attribute for the effective preference", () => {
    const root = { dataset: {} } as unknown as HTMLElement;
    applyReducedTransparencyAttribute(root, null, true);
    expect(root.dataset.reduceTransparency).toBe("true");
    applyReducedTransparencyAttribute(root, false, true);
    expect(root.dataset.reduceTransparency).toBe("false");
  });
});
