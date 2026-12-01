import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { AppsPage } from "./AppsPage";

const mocks = vi.hoisted(() => ({ state: {} as Record<string, unknown>, actions: {} as Record<string, unknown> }));

vi.mock("../state/store", () => ({
  getStore: () => ({ actions: mocks.actions }),
  useStore: () => mocks.state,
}));

describe("Apps page", () => {
  it("keeps MCP servers, skills, and the preset gallery in distinct sections", () => {
    mocks.state = { bots: [], automations: null };
    mocks.actions = { appsList: vi.fn(), appsPresets: vi.fn() };
    const html = renderToStaticMarkup(<AppsPage />);

    expect(html).toContain('data-testid="apps-page"');
    expect(html).toContain("MCP servers");
    expect(html).toContain("Skills");
    expect(html).toContain("Connect an app");
    expect(html).toContain('data-testid="apps-presets"');
    expect(html).toContain("No MCP servers installed");
  });
});
