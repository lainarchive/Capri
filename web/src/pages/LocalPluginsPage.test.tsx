import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { PluginManagerEntry, PluginStoreEntry } from "../lib/protocol";
import { LocalPluginsPage, PluginStorePanel, createPluginPageActions } from "./LocalPluginsPage";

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

const storeEntry: PluginStoreEntry = {
  id: "word-count",
  name: "Word Count",
  version: "1.0.0",
  description: "Count words in a project file.",
  author: "Capri",
  installed_version: null,
  update_available: false,
};

function findButton(node: unknown, testId: string): (() => void) | undefined {
  if (Array.isArray(node)) {
    for (const child of node) {
      const found = findButton(child, testId);
      if (found) return found;
    }
    return undefined;
  }
  if (typeof node !== "object" || node === null || !("props" in node)) return undefined;
  const element = node as { type?: unknown; props?: Record<string, unknown> };
  if (element.type === "button" && element.props?.["data-testid"] === testId) {
    return element.props.onClick as (() => void) | undefined;
  }
  return findButton(element.props?.children, testId);
}

describe("Plugins page", () => {
  it("shows the page header and opens installation from the Add plugin action", () => {
    mocks.store = {
      conn: "open",
      pluginManagerList: vi.fn().mockResolvedValue([plugin]),
      pluginManagerInspect: vi.fn().mockResolvedValue(plugin),
      pluginManagerInstall: vi.fn().mockResolvedValue(plugin),
      pluginManagerStoreCatalog: vi.fn().mockResolvedValue({ entries: [], error: null }),
      pluginManagerStoreInstall: vi.fn().mockResolvedValue(plugin),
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
      pluginManagerStoreCatalog: vi.fn().mockResolvedValue({ entries: [], error: null }),
      pluginManagerStoreInstall: vi.fn().mockResolvedValue(plugin),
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
      pluginManagerStoreCatalog: vi.fn().mockResolvedValue({ entries: [], error: null }),
      pluginManagerStoreInstall: vi.fn().mockResolvedValue(plugin),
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
      pluginManagerStoreCatalog: vi.fn().mockResolvedValue({ entries: [], error: null }),
      pluginManagerStoreInstall: vi.fn().mockResolvedValue(plugin),
      pluginManagerToggle: vi.fn().mockResolvedValue(undefined),
      pluginManagerRemove: vi.fn().mockResolvedValue(undefined),
      pluginManagerReload,
    });
    await expect(actions.reload()).resolves.toEqual([plugin]);
    expect(pluginManagerReload).toHaveBeenCalledOnce();
  });

  it("renders store entries and routes the Install button to plugins.store_install", async () => {
    const pluginManagerStoreInstall = vi.fn().mockResolvedValue(plugin);
    const store = {
      pluginManagerList: vi.fn().mockResolvedValue([plugin]),
      pluginManagerInspect: vi.fn().mockResolvedValue(plugin),
      pluginManagerInstall: vi.fn().mockResolvedValue(plugin),
      pluginManagerStoreCatalog: vi.fn().mockResolvedValue({ entries: [storeEntry], error: null }),
      pluginManagerStoreInstall,
      pluginManagerToggle: vi.fn().mockResolvedValue(undefined),
      pluginManagerRemove: vi.fn().mockResolvedValue(undefined),
      pluginManagerReload: vi.fn().mockResolvedValue([plugin]),
    };
    const actions = createPluginPageActions(store);
    const onInstall = vi.fn((id: string) => void actions.storeInstall(id));
    const panel = PluginStorePanel({
      entries: [storeEntry],
      plugins: [],
      loading: false,
      error: "",
      busy: false,
      installingId: null,
      onInstall,
      onRetry: vi.fn(),
    });
    const markup = renderToStaticMarkup(panel);

    expect(markup).toContain("Word Count");
    expect(markup).toContain('data-testid="store-install-word-count"');
    findButton(panel, "store-install-word-count")?.();
    await Promise.resolve();
    expect(onInstall).toHaveBeenCalledWith("word-count");
    expect(pluginManagerStoreInstall).toHaveBeenCalledWith("word-count");
  });

  it("does not offer a downgrade as an update", () => {
    const olderEntry = {
      ...storeEntry,
      version: "1.9.0",
      installed_version: "1.10.0",
      update_available: true,
    };
    const installed = { ...plugin, version: "1.10.0" };
    const panel = PluginStorePanel({
      entries: [olderEntry],
      plugins: [installed],
      loading: false,
      error: "",
      busy: false,
      installingId: null,
      onInstall: vi.fn(),
      onRetry: vi.fn(),
    });
    const markup = renderToStaticMarkup(panel);

    expect(markup).toContain(">Installed</button>");
    expect(markup).not.toContain("Update to v1.9.0");
  });

  it("does not offer a prerelease over an installed release", () => {
    const panel = PluginStorePanel({
      entries: [{ ...storeEntry, version: "1.0.0-rc.1" }],
      plugins: [{ ...plugin, version: "1.0.0" }],
      loading: false,
      error: "",
      busy: false,
      installingId: null,
      onInstall: vi.fn(),
      onRetry: vi.fn(),
    });

    const markup = renderToStaticMarkup(panel);
    expect(markup).toContain("Installed");
    expect(markup).not.toContain("Update to v1.0.0-rc.1");
  });

  it("offers prerelease and release updates in version order", () => {
    const release = PluginStorePanel({
      entries: [{ ...storeEntry, version: "1.0.0" }],
      plugins: [{ ...plugin, version: "1.0.0-rc.1" }],
      loading: false,
      error: "",
      busy: false,
      installingId: null,
      onInstall: vi.fn(),
      onRetry: vi.fn(),
    });
    const prerelease = PluginStorePanel({
      entries: [{ ...storeEntry, version: "1.0.0-rc.2" }],
      plugins: [{ ...plugin, version: "1.0.0-rc.1" }],
      loading: false,
      error: "",
      busy: false,
      installingId: null,
      onInstall: vi.fn(),
      onRetry: vi.fn(),
    });

    expect(renderToStaticMarkup(release)).toContain("Update to v1.0.0");
    expect(renderToStaticMarkup(prerelease)).toContain("Update to v1.0.0-rc.2");
  });

  it("offers non-numeric versions as updates without treating them as downgrades", () => {
    const panel = PluginStorePanel({
      entries: [{ ...storeEntry, version: "beta.1" }],
      plugins: [{ ...plugin, version: "beta.2" }],
      loading: false,
      error: "",
      busy: false,
      installingId: null,
      onInstall: vi.fn(),
      onRetry: vi.fn(),
    });

    expect(renderToStaticMarkup(panel)).toContain("Update to vbeta.1");
  });

  it("shows Install after another client removes a plugin before Store reopens", async () => {
    const cachedEntry = { ...storeEntry, installed_version: "1.0.0" };
    const store = {
      pluginManagerList: vi.fn().mockResolvedValueOnce([plugin]).mockResolvedValueOnce([]),
      pluginManagerInspect: vi.fn().mockResolvedValue(plugin),
      pluginManagerInstall: vi.fn().mockResolvedValue(plugin),
      pluginManagerStoreCatalog: vi.fn().mockResolvedValue({ entries: [cachedEntry], error: null }),
      pluginManagerStoreInstall: vi.fn().mockResolvedValue(plugin),
      pluginManagerToggle: vi.fn().mockResolvedValue(undefined),
      pluginManagerRemove: vi.fn().mockResolvedValue(undefined),
      pluginManagerReload: vi.fn().mockResolvedValue([]),
    };
    const actions = createPluginPageActions(store);
    await actions.storeData();
    const reopenedStore = await actions.storeData();
    const panel = PluginStorePanel({
      entries: reopenedStore.catalog.entries,
      plugins: reopenedStore.plugins,
      loading: false,
      error: "",
      busy: false,
      installingId: null,
      onInstall: vi.fn(),
      onRetry: vi.fn(),
    });
    const markup = renderToStaticMarkup(panel);

    expect(store.pluginManagerList).toHaveBeenCalledTimes(2);
    expect(store.pluginManagerStoreCatalog).toHaveBeenCalledTimes(2);
    expect(reopenedStore.plugins).toEqual([]);
    expect(markup).toContain(">Install</button>");
  });

  it("shows an inline store error and calls Retry", () => {
    const onRetry = vi.fn();
    const panel = PluginStorePanel({
      entries: [],
      plugins: [],
      loading: false,
      error: "Store unavailable",
      busy: false,
      installingId: null,
      onInstall: vi.fn(),
      onRetry,
    });
    const markup = renderToStaticMarkup(panel);

    expect(markup).toContain('role="alert"');
    expect(markup).toContain("Store unavailable");
    findButton(panel, "store-retry")?.();
    expect(onRetry).toHaveBeenCalledOnce();
  });
});
