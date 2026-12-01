import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { initialState, PALETTES } from "./store";

function memoryStorage() {
  const values = new Map<string, string>();
  return {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, String(value)),
    removeItem: (key: string) => values.delete(key),
    clear: () => values.clear(),
  };
}

describe("appearance defaults", () => {
  beforeEach(() => vi.stubGlobal("localStorage", memoryStorage()));
  afterEach(() => vi.unstubAllGlobals());

  it("starts new installs in Tahoe Glass dark", () => {
    const { ui } = initialState();

    expect(ui.theme).toBe("dark");
    expect(ui.look.palette).toBe("tahoe");
    expect(ui.look.layout).toBe("omher");
    expect(PALETTES).toEqual(["omh", "graphite", "ocean", "forest", "sunset", "rose", "tahoe"]);
  });

  it("migrates saved appearance preferences without replacing them", () => {
    localStorage.setItem("omher.theme", "light");
    localStorage.setItem("omher.look", JSON.stringify({ palette: "ocean", bubbles: "solid", text: "medium", layout: "codex" }));

    const { ui } = initialState();

    expect(ui.theme).toBe("light");
    expect(ui.look).toEqual({ palette: "ocean", bubbles: "solid", text: "medium", layout: "codex" });
    expect(localStorage.getItem("capri.theme")).toBe("light");
    expect(localStorage.getItem("capri.look")).toBe(JSON.stringify({ palette: "ocean", bubbles: "solid", text: "medium", layout: "codex" }));
    expect(localStorage.getItem("omher.theme")).toBeNull();
    expect(localStorage.getItem("omher.look")).toBeNull();
  });
});
