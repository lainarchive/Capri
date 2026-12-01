import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import type { PluginManagerEntry } from "../lib/protocol";
import { useStore } from "../state/store";
import { getHost } from "../sessions/host";
import { Popover } from "../ui";
import { PageHead, Toggle } from "./kit";
import { t, type Key } from "../i18n";

type PluginPageStore = Pick<
  ReturnType<typeof useStore>,
  | "pluginManagerList"
  | "pluginManagerInspect"
  | "pluginManagerInstall"
  | "pluginManagerToggle"
  | "pluginManagerRemove"
  | "pluginManagerReload"
>;

const errorMessage = (reason: unknown) =>
  reason instanceof Error
    ? reason.message
    : typeof reason === "object" && reason !== null && "message" in reason && typeof reason.message === "string"
      ? reason.message
      : String(reason);

const countLabel = (count: number, one: Key, many: Key) => t(count === 1 ? one : many, { n: count });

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
      setError(errorMessage(reason));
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
      setError(errorMessage(reason));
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
      setError(errorMessage(reason));
    }
  };

  const chooseFolder = async () => {
    try {
      const host = getHost();
      const selected = await host.pickFolder(path.trim() || await host.home());
      if (selected) setPath(selected);
    } catch (reason) {
      setError(errorMessage(reason));
    }
  };

  const toggle = async (plugin: PluginManagerEntry, enabled: boolean) => {
    setBusy(true);
    try {
      setPlugins(await actions.toggle(plugin.id, enabled));
      window.dispatchEvent(new Event("capri-plugins-change"));
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (plugin: PluginManagerEntry) => {
    if (!window.confirm(t("plug.manager.confirmRemove", { name: plugin.name }))) return;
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
        title={t("plug.title")}
        sub={t("plug.manager.sub")}
        right={<button className="pg-btn pri" type="button" onClick={() => setAdding(true)}>{t("plug.manager.add")}</button>}
      />
      <div className="pg-scroll pl-local-content">
        {error && <p className="pg-err" role="alert" data-testid="page-error">{error}</p>}
        {!loaded ? (
          <div className="pg-empty" role="status">{t("plug.manager.loading")}</div>
        ) : plugins.length === 0 ? (
          <div className="pg-empty pl-local-empty" data-testid="plugin-empty">
            <b>{t("plug.manager.empty")}</b>
            <span>{t("plug.manager.emptyHint")}</span>
            <button className="pg-btn pri" type="button" onClick={() => setAdding(true)}>{t("plug.manager.add")}</button>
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
                <span>{countLabel(plugin.tools.length, "plug.manager.tool", "plug.manager.toolsCount")}</span>
                <span>{countLabel(plugin.skills.length, "plug.manager.skill", "plug.manager.skillsCount")}</span>
                <span>{countLabel(plugin.mcp.length, "plug.manager.mcpServer", "plug.manager.mcpServersCount")}</span>
                <span>{countLabel(plugin.panels.length, "plug.manager.panel", "plug.manager.panelsCount")}</span>
              </div>
                </div>
                <div className="pl-local-actions">
                  <Toggle
                    on={plugin.enabled}
                    label={t(plugin.enabled ? "plug.manager.disable" : "plug.manager.enable", { name: plugin.name })}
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
        {busy && loaded && <p className="pl-local-status" role="status">{t("plug.manager.updating")}</p>}
      </div>

      {adding && (
        <div className="pl-scrim" role="presentation" onMouseDown={(event) => { if (event.target === event.currentTarget) setAdding(false); }}>
          <section className="pl-sheet" role="dialog" aria-modal="true" aria-labelledby="plugin-add-title">
            <div className="pl-sheet-top">
              <button className="pg-x" type="button" onClick={() => setAdding(false)} aria-label={t("plug.manager.close")}>×</button>
              <div>
                <h2 id="plugin-add-title">{t("plug.manager.add")}</h2>
                <p className="pl-ds">{t("plug.manager.folderHelp")}</p>
              </div>
            </div>
            <form onSubmit={(event) => void install(event)}>
              <label className="pl-local-label" htmlFor="plugin-folder">{t("plug.manager.folderLabel")}</label>
              <div className="pl-local-controls">
                <input
                  id="plugin-folder"
                  value={path}
                  onChange={(event) => setPath(event.target.value)}
                  placeholder={t("plug.manager.pathPlaceholder")}
                  autoComplete="off"
                />
                <button className="pg-btn" type="button" onClick={() => void chooseFolder()}>{t("plug.manager.chooseFolder")}</button>
              </div>
              <label className="pl-local-replace">
                <input type="checkbox" checked={replace} onChange={(event) => setReplace(event.target.checked)} />
                {t("plug.manager.replace")}
              </label>
              {error && <p className="pg-err" role="alert">{error}</p>}
              <div className="pl-sheet-btns">
                <button className="pg-btn" type="button" onClick={() => setAdding(false)}>{t("plug.manager.cancel")}</button>
                <button className="pg-btn pri" type="submit" disabled={busy || !path.trim()}>
                  {busy ? t("plug.manager.installing") : t("plug.install")}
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
              <button className="pg-x" type="button" onClick={() => setDetails(null)} aria-label={t("plug.manager.close")}>×</button>
              <div>
                <h2 id="plugin-inspect-title">{details.name} <span className="pl-badge">{details.version}</span></h2>
                <p className="pl-ds">{details.description}</p>
              </div>
            </div>
            <dl className="pl-facts">
              <dt>{t("plug.manager.id")}</dt><dd className="mono">{details.id}</dd>
              <dt>{t("plug.manager.tools")}</dt><dd>{details.tools.length ? details.tools.map((tool) => <p key={tool.name}><b>{tool.name}</b> — {tool.description}</p>) : <span className="pl-quiet">{t("plug.manager.none")}</span>}</dd>
              <dt>{t("plug.manager.skills")}</dt><dd>{details.skills.length ? details.skills.map((skill) => <p key={skill.name}><b>{skill.name}</b> — {skill.description}</p>) : <span className="pl-quiet">{t("plug.manager.none")}</span>}</dd>
              <dt>{t("plug.manager.mcpServers")}</dt><dd>{details.mcp.length ? details.mcp.map((server) => <p key={server.id}>{server.name} · {server.transport} · {server.enabled ? t("plug.manager.enabled") : t("plug.manager.disabled")}</p>) : <span className="pl-quiet">{t("plug.manager.none")}</span>}</dd>
              <dt>{t("plug.manager.panels")}</dt><dd>{details.panels.length ? details.panels.map((panel) => <p key={panel.id}>{panel.title} <span className="pl-quiet">({panel.id})</span></p>) : <span className="pl-quiet">{t("plug.manager.none")}</span>}</dd>
            </dl>
            <div className="pl-sheet-btns">
              <button className="pg-btn" type="button" onClick={() => setDetails(null)}>{t("plug.manager.close")}</button>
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
        aria-label={t("plug.manager.moreOptionsFor", { name: plugin.name })}
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        ⋯
      </button>
      <Popover open={open} onClose={() => setOpen(false)} align="right" width={150} label={t("plug.manager.options", { name: plugin.name })}>
        <div className="pl-local-menu-items">
          <button type="button" onClick={() => { setOpen(false); onInspect(); }}>{t("plug.manager.inspect")}</button>
          <button type="button" onClick={() => { setOpen(false); onRemove(); }}>{t("plug.remove")}</button>
        </div>
      </Popover>
    </span>
  );
}
