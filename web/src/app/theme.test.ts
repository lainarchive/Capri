import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("react", async (importOriginal) => {
  const react = await importOriginal<typeof import("react")>();
  return { ...react, useEffect: (effect: () => void) => effect() };
});

import { useLookAttributes } from "./theme";

describe("look attributes", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("writes the selected layout to the document root", () => {
    const root = { dataset: {} as DOMStringMap };
    vi.stubGlobal("document", { documentElement: root });

    useLookAttributes({ palette: "tahoe", bubbles: "soft", text: "small", layout: "codex", missionControl: true, reviewMode: true, commandPalette: true });

    expect(root.dataset.layout).toBe("codex");
  });
});
