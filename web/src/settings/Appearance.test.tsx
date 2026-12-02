import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { Appearance } from "./Appearance";

const state = vi.hoisted(() => ({
  ui: { theme: "dark", look: { palette: "tahoe", bubbles: "soft", text: "small", layout: "omher" } },
  setLook: vi.fn(),
  setTheme: vi.fn(),
}));

vi.mock("../state/store", () => ({
  useStore: () => state,
  PALETTES: ["omh", "graphite", "ocean", "forest", "sunset", "rose", "tahoe"],
  BUBBLE_STYLES: ["soft", "solid", "open"],
}));

describe("Appearance layout", () => {
  it("offers all layouts and feature switches before colour", () => {
    const html = renderToStaticMarkup(<Appearance />);

    expect(html).toContain('aria-label="Layout"');
    expect(html).toContain("Omher");
    expect(html).toContain("Codex");
    expect(html).toContain("Rail");
    expect(html).toContain("Mission Control");
    expect(html).toContain("Review mode");
    expect(html).toContain("Command palette");
    expect(html).toContain("Reduce transparency");
    expect(html).toContain('data-testid="look-reduceTransparency"');
    expect(html).toContain("Import VS Code theme");
    expect(html).toContain("Reset theme");
    expect(html).toContain("A grid of every live thread, Ctrl+Shift+M");
    expect(html).toContain("Swap a thread");
    expect(html).toContain("changed files");
    expect(html).toContain("Ctrl+K to jump anywhere or run a command");
    expect(html.indexOf("Layout")).toBeLessThan(html.indexOf("Colour"));
  });
});

describe("Appearance backgrounds", () => {
  it("lists the default, every wallpaper and an import button", () => {
    const html = renderToStaticMarkup(<Appearance />);
    expect(html).toContain('aria-label="Background"');
    for (const id of ["default", "glass", "aurora", "orbs", "shards", "nebula", "rain", "skyline", "capri", "daylight"]) {
      expect(html).toContain('data-testid="background-' + id + '"');
    }
    expect(html).toContain("Import image");
    expect(html).not.toContain('data-testid="background-custom"');
  });
});
