import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { PluginManagerEntry } from "../lib/protocol";
import { LocalPluginsPage, createPluginPageActions } from "./LocalPluginsPage";

const mocks = vi.hoisted(() => ({ store: {} as Record<string, unknown> }));
vi.mock("../state/store", () => ({ useStore: () => mocks.store }));

const plugin: PluginManagerEntry = {
  id: "word-count",
  name: "Word Count",
  version: "1.0.0",
  description: "Count words in a project file.",
  enabled: true,
  tools: [{ name: "count_words", description: "Count words.", input_schema: { type: "object" } }],
  skills: [{ name: "word-count", description: "Count files.", path: "SKILL.md" }],
  mcp: [],
  panels: [{ id: "summary", title: "Word Count", path: "panel.html" }],
};

describe("Plugins page", () => {
  it("shows the page header and opens installation from the Add plugin action", () => {
    mocks.store = {
      conn: "open",
      pluginManagerList: vi.fn().mockResolvedValue([plugin]),
      pluginManagerInspect: vi.fn().mockResolvedValue(plugin),
      pluginManagerInstall: vi.fn().mockResolvedValue(plugin),
      pluginManagerToggle: vi.fn().mockResolvedValue(undefined),
      pluginManagerRemove: vi.fn().mockResolvedValue(undefined),
      pluginManagerReload: vi.fn().mockResolvedValue([plugin]),
    };
    const html = renderToStaticMarkup(<LocalPluginsPage />);
    expect(html).toContain('data-testid="plugins-page"');
    expect(html).toContain('class="head pg-head"');
    expect(html).toContain("Add plugin");
    expect(html).toContain("Loading installed plugins");
  });

  it("wires install, inspect, enable, and remove to the global bridge actions", async () => {
    const store = {
      pluginManagerList: vi.fn().mockResolvedValue([plugin]),
      pluginManagerInspect: vi.fn().mockResolvedValue(plugin),
      pluginManagerInstall: vi.fn().mockResolvedValue(plugin),
      pluginManagerToggle: vi.fn().mockResolvedValue(undefined),
      pluginManagerRemove: vi.fn().mockResolvedValue(undefined),
      pluginManagerReload: vi.fn().mockResolvedValue([plugin]),
    };
    const actions = createPluginPageActions(store);

    await expect(actions.install("/tmp/word-count", false)).resolves.toEqual({ plugin, plugins: [plugin] });
    await expect(actions.inspect("word-count")).resolves.toEqual(plugin);
    await expect(actions.toggle("word-count", false)).resolves.toEqual([plugin]);
    await expect(actions.remove("word-count")).resolves.toEqual([plugin]);

    expect(store.pluginManagerInstall).toHaveBeenCalledWith("/tmp/word-count", false);
    expect(store.pluginManagerInspect).toHaveBeenCalledWith("word-count");
    expect(store.pluginManagerToggle).toHaveBeenCalledWith("word-count", false);
    expect(store.pluginManagerRemove).toHaveBeenCalledWith("word-count");
  });

  it("keeps the enabled state returned after an enable request", async () => {
    const enabled = { ...plugin, enabled: true };
    const store = {
      pluginManagerList: vi.fn().mockResolvedValue([enabled]),
      pluginManagerInspect: vi.fn().mockResolvedValue(plugin),
      pluginManagerInstall: vi.fn().mockResolvedValue(plugin),
      pluginManagerToggle: vi.fn().mockResolvedValue(undefined),
      pluginManagerRemove: vi.fn().mockResolvedValue(undefined),
      pluginManagerReload: vi.fn().mockResolvedValue([enabled]),
    };
    const actions = createPluginPageActions(store);

    await expect(actions.toggle("word-count", true)).resolves.toEqual([enabled]);
    expect(store.pluginManagerToggle).toHaveBeenCalledWith("word-count", true);
    expect(store.pluginManagerReload).toHaveBeenCalledOnce();
  });

  it("loads the installed row when the fake bridge replies to reload", async () => {
    const pluginManagerReload = vi.fn().mockResolvedValue([plugin]);
    const actions = createPluginPageActions({
      pluginManagerList: vi.fn().mockResolvedValue([]),
      pluginManagerInspect: vi.fn().mockResolvedValue(plugin),
      pluginManagerInstall: vi.fn().mockResolvedValue(plugin),
      pluginManagerToggle: vi.fn().mockResolvedValue(undefined),
      pluginManagerRemove: vi.fn().mockResolvedValue(undefined),
      pluginManagerReload,
    });
    await expect(actions.reload()).resolves.toEqual([plugin]);
    expect(pluginManagerReload).toHaveBeenCalledOnce();
  });
});
