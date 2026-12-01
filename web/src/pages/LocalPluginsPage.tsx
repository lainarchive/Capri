import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import type { PluginManagerEntry } from "../lib/protocol";
import { useStore } from "../state/store";
import { getHost } from "../sessions/host";
import { PageBack } from "../app/PageBack";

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
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const loadPlugins = actions.reload;

  const reload = useCallback(async () => {
    setBusy(true);
    try {
      setPlugins(await loadPlugins());
      setError("");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(false);
    }
  }, [loadPlugins]);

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
      const plugin = result.plugin;
      setDetails(plugin);
      setPath("");
      setError("");
      window.dispatchEvent(new Event("capri-plugins-change"));
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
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

  return (
    <main className="pg-body plugin-manager" data-testid="plugins-page">
      <header className="pg-head">
        <div>
          <PageBack />
          <h1>Plugins</h1>
          <p className="pg-sub">Install local Capri plugins and manage their tools, skills, MCP servers, and panels.</p>
        </div>
        <button className="pg-btn" type="button" onClick={() => void reload()} disabled={busy}>
          Reload
        </button>
      </header>
      <div className="pg-scroll">
        <form className="pl-local-install" onSubmit={(event) => void install(event)}>
          <label htmlFor="plugin-folder">Plugin folder</label>
          <div className="pl-local-controls">
            <input
              id="plugin-folder"
              value={path}
              onChange={(event) => setPath(event.target.value)}
              placeholder="/path/to/plugin"
              autoComplete="off"
            />
            <button className="pg-btn" type="button" onClick={() => void chooseFolder()}>Choose folder</button>
            <label className="pl-local-replace">
              <input type="checkbox" checked={replace} onChange={(event) => setReplace(event.target.checked)} />
              Replace existing
            </label>
            <button className="pg-btn pri" type="submit" disabled={busy || !path.trim()}>
              Install
            </button>
          </div>
        </form>
        {error && <p className="pg-err" role="alert">{error}</p>}
        {plugins.length === 0 ? (
          <div className="pg-empty" data-testid="plugin-empty">No plugins installed.</div>
        ) : (
          <div className="pl-grid" data-testid="plugin-list">
            {plugins.map((plugin) => (
              <article className="pl-card" key={plugin.id} data-testid={`plugin-${plugin.id}`}>
                <div className="pl-main">
                  <div className="pl-nm"><span className="pl-nm-t">{plugin.name}</span><span className="pl-badge">{plugin.version}</span></div>
                  <p className="pl-ds">{plugin.description}</p>
                  <div className="pl-adds">
                    <span>{plugin.tools.length} tools</span>
                    <span>{plugin.skills.length} skills</span>
                    <span>{plugin.mcp.length} MCP</span>
                    <span>{plugin.panels.length} panels</span>
                  </div>
                </div>
                <div className="pl-ctl">
                  <button className="pg-btn" type="button" onClick={() => void inspect(plugin.id)}>Inspect</button>
                  <button
                    className="pg-btn"
                    type="button"
                    onClick={() => {
                      void actions.toggle(plugin.id, !plugin.enabled)
                        .then((rows) => {
                          setPlugins(rows);
                          window.dispatchEvent(new Event("capri-plugins-change"));
                        })
                        .catch((reason) => setError(reason instanceof Error ? reason.message : String(reason)));
                    }}
                  >
                    {plugin.enabled ? "Disable" : "Enable"}
                  </button>
                  <button
                    className="pg-btn danger"
                    type="button"
                    onClick={() => {
                      if (window.confirm(`Remove ${plugin.name}?`)) {
                        void actions.remove(plugin.id)
                          .then((rows) => {
                            setPlugins(rows);
                            setDetails(null);
                            window.dispatchEvent(new Event("capri-plugins-change"));
                          })
                          .catch((reason) => setError(reason instanceof Error ? reason.message : String(reason)));
                      }
                    }}
                  >
                    Remove
                  </button>
                </div>
                {details?.id === plugin.id && (
                  <div className="pl-local-details" data-testid={`plugin-details-${plugin.id}`}>
                    <button className="pg-x" type="button" onClick={() => setDetails(null)} aria-label="Close plugin details">×</button>
                    {details.tools.length > 0 && <section><h3>Tools</h3>{details.tools.map((tool) => <p key={tool.name}><b>{tool.name}</b> — {tool.description}</p>)}</section>}
                    {details.skills.length > 0 && <section><h3>Skills</h3>{details.skills.map((skill) => <p key={skill.name}><b>{skill.name}</b> — {skill.description}</p>)}</section>}
                    {details.mcp.length > 0 && <section><h3>MCP servers</h3>{details.mcp.map((server) => <p key={server.id}>{server.name} · {server.transport} · {server.enabled ? "enabled" : "disabled"}</p>)}</section>}
                    {details.panels.length > 0 && <section><h3>Panels</h3>{details.panels.map((panel) => <p key={panel.id}>{panel.title} <span className="pl-quiet">({panel.id})</span></p>)}</section>}
                  </div>
                )}
              </article>
            ))}
          </div>
        )}
      </div>
    </main>
  );
}
