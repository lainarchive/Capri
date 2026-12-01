import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import type { PluginManagerEntry } from "../lib/protocol";
import { useStore } from "../state/store";
import { getHost } from "../sessions/host";
import { Popover } from "../ui";
import { PageHead, Toggle } from "./kit";

type PluginPageStore = Pick<
  ReturnType<typeof useStore>,
  | "pluginManagerList"
  | "pluginManagerInspect"
  | "pluginManagerInstall"
  | "pluginManagerToggle"
  | "pluginManagerRemove"
  | "pluginManagerReload"
>;

export function createPluginPageActions(store: PluginPageStore) {
  return {
    reload: () => store.pluginManagerReload(),
    inspect: (id: string) => store.pluginManagerInspect(id),
    async install(path: string, replace: boolean) {
      const plugin = await store.pluginManagerInstall(path, replace);
      return { plugin, plugins: await store.pluginManagerList() };
    },
    async toggle(id: string, enabled: boolean) {
      await store.pluginManagerToggle(id, enabled);
      return store.pluginManagerReload();
    },
    async remove(id: string) {
      await store.pluginManagerRemove(id);
      return store.pluginManagerReload();
    },
  };
}

export function LocalPluginsPage() {
  const store = useStore();
  const actions = useMemo(
    () => createPluginPageActions(store),
    [
      store.pluginManagerList,
      store.pluginManagerInspect,
      store.pluginManagerInstall,
      store.pluginManagerToggle,
      store.pluginManagerRemove,
      store.pluginManagerReload,
    ],
  );
  const [plugins, setPlugins] = useState<PluginManagerEntry[]>([]);
  const [path, setPath] = useState("");
  const [replace, setReplace] = useState(false);
  const [details, setDetails] = useState<PluginManagerEntry | null>(null);
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [loaded, setLoaded] = useState(false);

  const reload = useCallback(async () => {
    setBusy(true);
    try {
      setPlugins(await actions.reload());
      setError("");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setLoaded(true);
      setBusy(false);
    }
  }, [actions]);

  useEffect(() => {
    if (store.conn === "open") void reload();
  }, [store.conn, reload]);

  const install = async (event: FormEvent) => {
    event.preventDefault();
    if (!path.trim() || busy) return;
    setBusy(true);
    try {
      const result = await actions.install(path.trim(), replace);
      setPlugins(result.plugins);
      setDetails(result.plugin);
      setPath("");
      setAdding(false);
      setError("");
      window.dispatchEvent(new Event("capri-plugins-change"));
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setLoaded(true);
      setBusy(false);
    }
  };

  const inspect = async (id: string) => {
    try {
      setDetails(await actions.inspect(id));
      setError("");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  };

  const chooseFolder = async () => {
    try {
      const host = getHost();
      const selected = await host.pickFolder(path.trim() || await host.home());
      if (selected) setPath(selected);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  };

  const toggle = async (plugin: PluginManagerEntry, enabled: boolean) => {
    setBusy(true);
    try {
      setPlugins(await actions.toggle(plugin.id, enabled));
      window.dispatchEvent(new Event("capri-plugins-change"));
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (plugin: PluginManagerEntry) => {
    if (!window.confirm(`Remove ${plugin.name}?`)) return;
    setBusy(true);
    try {
      setPlugins(await actions.remove(plugin.id));
      setDetails((current) => current?.id === plugin.id ? null : current);
      window.dispatchEvent(new Event("capri-plugins-change"));
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="pg-body plugin-manager" data-testid="plugins-page">
      <PageHead
        title="Plugins"
        sub="Install and manage project tools, skills, MCP servers, and panels."
        right={<button className="pg-btn pri" type="button" onClick={() => setAdding(true)}>Add plugin</button>}
      />
      <div className="pg-scroll pl-local-content">
        {error && <p className="pg-err" role="alert" data-testid="page-error">{error}</p>}
        {!loaded ? (
          <div className="pg-empty" role="status">Loading installed plugins…</div>
        ) : plugins.length === 0 ? (
          <div className="pg-empty pl-local-empty" data-testid="plugin-empty">
            <b>No plugins installed</b>
            <span>Add a local plugin folder to make its tools, skills, and panels available.</span>
            <button className="pg-btn pri" type="button" onClick={() => setAdding(true)}>Add plugin</button>
          </div>
        ) : (
          <div className="pl-local-list" data-testid="plugin-list">
            {plugins.map((plugin) => (
              <article className="pl-local-row" key={plugin.id} data-testid={`plugin-${plugin.id}`}>
                <div className="pl-local-main">
                  <div className="pl-local-name">
                    <strong>{plugin.name}</strong>
                    <span className="pl-badge">{plugin.version}</span>
                  </div>
                  <p>{plugin.description}</p>
                  <div className="pl-adds">
                    <span>{plugin.tools.length} tools</span>
                    <span>{plugin.skills.length} skills</span>
                    <span>{plugin.mcp.length} MCP</span>
                    <span>{plugin.panels.length} panels</span>
                  </div>
                </div>
                <div className="pl-local-actions">
                  <Toggle
                    on={plugin.enabled}
                    label={`${plugin.enabled ? "Disable" : "Enable"} ${plugin.name}`}
                    onChange={(enabled) => void toggle(plugin, enabled)}
                    disabled={busy}
                    testId={`plugin-toggle-${plugin.id}`}
                  />
                  <PluginMenu
                    plugin={plugin}
                    onInspect={() => void inspect(plugin.id)}
                    onRemove={() => void remove(plugin)}
                  />
                </div>
              </article>
            ))}
          </div>
        )}
        {busy && loaded && <p className="pl-local-status" role="status">Updating plugins…</p>}
      </div>

      {adding && (
        <div className="pl-scrim" role="presentation" onMouseDown={(event) => { if (event.target === event.currentTarget) setAdding(false); }}>
          <section className="pl-sheet" role="dialog" aria-modal="true" aria-labelledby="plugin-add-title">
            <div className="pl-sheet-top">
              <button className="pg-x" type="button" onClick={() => setAdding(false)} aria-label="Close">×</button>
              <div>
                <h2 id="plugin-add-title">Add plugin</h2>
                <p className="pl-ds">Choose a local folder containing capri-plugin.json.</p>
              </div>
            </div>
            <form onSubmit={(event) => void install(event)}>
              <label className="pl-local-label" htmlFor="plugin-folder">Plugin folder</label>
              <div className="pl-local-controls">
                <input
                  id="plugin-folder"
                  value={path}
                  onChange={(event) => setPath(event.target.value)}
                  placeholder="/path/to/plugin"
                  autoComplete="off"
                />
                <button className="pg-btn" type="button" onClick={() => void chooseFolder()}>Choose folder</button>
              </div>
              <label className="pl-local-replace">
                <input type="checkbox" checked={replace} onChange={(event) => setReplace(event.target.checked)} />
                Replace existing
              </label>
              {error && <p className="pg-err" role="alert">{error}</p>}
              <div className="pl-sheet-btns">
                <button className="pg-btn" type="button" onClick={() => setAdding(false)}>Cancel</button>
                <button className="pg-btn pri" type="submit" disabled={busy || !path.trim()}>
                  {busy ? "Installing…" : "Install"}
                </button>
              </div>
            </form>
          </section>
        </div>
      )}

      {details && (
        <div className="pl-scrim" role="presentation" onMouseDown={(event) => { if (event.target === event.currentTarget) setDetails(null); }}>
          <section className="pl-sheet pl-local-inspect" role="dialog" aria-modal="true" aria-labelledby="plugin-inspect-title">
            <div className="pl-sheet-top">
              <button className="pg-x" type="button" onClick={() => setDetails(null)} aria-label="Close">×</button>
              <div>
                <h2 id="plugin-inspect-title">{details.name} <span className="pl-badge">{details.version}</span></h2>
                <p className="pl-ds">{details.description}</p>
              </div>
            </div>
            <dl className="pl-facts">
              <dt>Plugin ID</dt><dd className="mono">{details.id}</dd>
              <dt>Tools</dt><dd>{details.tools.length ? details.tools.map((tool) => <p key={tool.name}><b>{tool.name}</b> — {tool.description}</p>) : <span className="pl-quiet">None</span>}</dd>
              <dt>Skills</dt><dd>{details.skills.length ? details.skills.map((skill) => <p key={skill.name}><b>{skill.name}</b> — {skill.description}</p>) : <span className="pl-quiet">None</span>}</dd>
              <dt>MCP servers</dt><dd>{details.mcp.length ? details.mcp.map((server) => <p key={server.id}>{server.name} · {server.transport} · {server.enabled ? "enabled" : "disabled"}</p>) : <span className="pl-quiet">None</span>}</dd>
              <dt>Panels</dt><dd>{details.panels.length ? details.panels.map((panel) => <p key={panel.id}>{panel.title} <span className="pl-quiet">({panel.id})</span></p>) : <span className="pl-quiet">None</span>}</dd>
            </dl>
            <div className="pl-sheet-btns">
              <button className="pg-btn" type="button" onClick={() => setDetails(null)}>Close</button>
            </div>
          </section>
        </div>
      )}
    </main>
  );
}

function PluginMenu({
  plugin,
  onInspect,
  onRemove,
}: {
  plugin: PluginManagerEntry;
  onInspect: () => void;
  onRemove: () => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <span className="pl-local-menu">
      <button
        className="pg-btn pl-local-dots"
        type="button"
        aria-label={`More options for ${plugin.name}`}
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        ⋯
      </button>
      <Popover open={open} onClose={() => setOpen(false)} align="right" width={150} label={`${plugin.name} options`}>
        <div className="pl-local-menu-items">
          <button type="button" onClick={() => { setOpen(false); onInspect(); }}>Inspect</button>
          <button type="button" onClick={() => { setOpen(false); onRemove(); }}>Remove</button>
        </div>
      </Popover>
    </span>
  );
}
