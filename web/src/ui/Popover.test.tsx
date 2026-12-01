import { describe, expect, it } from "vitest";
import { choosePopoverPlacement } from "./Popover";

describe("Popover placement", () => {
  it("flips above its anchor when there is not enough room below", () => {
    expect(choosePopoverPlacement({ top: 700, bottom: 740 }, 240, 800)).toBe("top");
  });
});
