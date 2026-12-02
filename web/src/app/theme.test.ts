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

    useLookAttributes({ palette: "tahoe", bubbles: "soft", text: "small", layout: "codex", missionControl: true, reviewMode: true, commandPalette: true, background: "default", reduceTransparency: null });

    expect(root.dataset.layout).toBe("codex");
  });
});

describe("applyBackground", () => {
  it("sets and clears the wallpaper on the root element", async () => {
    const { applyBackground } = await import("./theme");
    const props = new Map<string, string>();
    const root = {
      dataset: {} as DOMStringMap,
      style: { setProperty: (k: string, v: string) => props.set(k, v), removeProperty: (k: string) => props.delete(k) },
    } as unknown as HTMLElement;
    applyBackground(root, "custom", 'data:image/jpeg;base64,"AA');
    expect(root.dataset.bg).toBe("custom");
    expect(props.get("--capri-wallpaper")).toBe('url("data:image/jpeg;base64,%22AA")');
    applyBackground(root, "default", null);
    expect(root.dataset.bg).toBeUndefined();
    expect(props.has("--capri-wallpaper")).toBe(false);
  });
});
