import { useCallback, useEffect, useState, type FormEvent } from "react";
import type { AppPreset, InstalledMcpServer, InstalledSkill } from "../lib/protocol";
import { t } from "../i18n";
import { getStore, useStore } from "../state/store";
import { PageHead, Toggle, errorLine } from "../pages/kit";
import "../pages/pages.css";
import "./apps.css";

type Loaded = { mcp: InstalledMcpServer[]; skills: InstalledSkill[] };

export function AppsPage() {
  const s = useStore();
  const [loaded, setLoaded] = useState<Loaded>({ mcp: [], skills: [] });
  const [presets, setPresets] = useState<AppPreset[]>([]);
  const [selected, setSelected] = useState<AppPreset | null>(null);
  const [folder, setFolder] = useState("");
  const [token, setToken] = useState("");
  const [customName, setCustomName] = useState("");
  const [customType, setCustomType] = useState<"stdio" | "http">("stdio");
  const [command, setCommand] = useState("");
  const [args, setArgs] = useState("");
  const [url, setUrl] = useState("");
  const [customEnv, setCustomEnv] = useState("{}");
  const [headers, setHeaders] = useState("{}");
  const [toolTarget, setToolTarget] = useState<string | null>(null);
  const [tools, setTools] = useState<{ name: string; description: string }[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    const actions = getStore().actions;
    const [apps, options] = await Promise.all([actions.appsList(), actions.appsPresets()]);
    setLoaded(apps);
    setPresets(options);
  }, []);

  useEffect(() => {
    void refresh().catch((reason) => setError(errorLine(reason, "Capri")));
  }, [refresh]);

  const openPreset = (preset: AppPreset) => {
    setSelected(preset);
    setError(null);
    setFolder("");
    setToken("");
    setCustomName(preset.name);
  };

  const install = async (event: FormEvent) => {
    event.preventDefault();
    if (!selected) return;
    setBusy("install");
    setError(null);
    try {
      if (selected.id === "custom") {
        const id = customName.trim().toLowerCase().replace(/[^a-z0-9-]+/g, "-").replace(/^-|-$/g, "");
        const transport = customType === "stdio"
          ? { type: "stdio", command: command.trim(), args: args.trim() ? args.trim().split(/\s+/) : [], env: JSON.parse(customEnv) as Record<string, string> }
          : { type: "http", url: url.trim(), headers: JSON.parse(headers) as Record<string, string> };
        await s.appsInstall({ preset: "custom", server: { id, name: customName.trim(), enabled: true, transport } });
      } else {
        await s.appsInstall({
          preset: selected.id,
          ...(selected.id === "filesystem" ? { folder: folder.trim() } : {}),
          ...(selected.id === "github" ? { env: { GITHUB_PERSONAL_ACCESS_TOKEN: token } } : {}),
        });
      }
      setSelected(null);
      setToken("");
      await refresh();
    } catch (reason) {
      setError(errorLine(reason, "Capri"));
    } finally {
      setBusy(null);
    }
  };

  const toggle = async (server: InstalledMcpServer, enabled: boolean) => {
    setBusy(server.id);
    setError(null);
    try {
      if (server.plugin_id) await s.pluginManagerToggle(server.plugin_id, enabled);
      else await s.appsToggle(server.id, enabled);
      await refresh();
    } catch (reason) {
      setError(errorLine(reason, server.name));
    } finally {
      setBusy(null);
    }
  };

  const remove = async (server: InstalledMcpServer) => {
    if (server.plugin_id && !window.confirm(t("apps.removePluginConfirm", { name: server.name }))) return;
    setBusy(server.id);
    setError(null);
    try {
      if (server.plugin_id) await s.pluginManagerRemove(server.plugin_id);
      else await s.appsRemove(server.id);
      await refresh();
    } catch (reason) {
      setError(errorLine(reason, server.name));
    } finally {
      setBusy(null);
    }
  };

  const showTools = async (server: InstalledMcpServer) => {
    setBusy(server.id);
    setError(null);
    try {
      setTools(await s.appsTools(server.id));
      setToolTarget((current) => current === server.id ? null : server.id);
    } catch (reason) {
      setError(errorLine(reason, server.name));
    } finally {
      setBusy(null);
    }
  };

  const toggleSkill = async (skill: InstalledSkill, enabled: boolean) => {
    if (!skill.plugin_id) return;
    setBusy(skill.plugin_id);
    try {
      await s.pluginManagerToggle(skill.plugin_id, enabled);
      await refresh();
    } catch (reason) {
      setError(errorLine(reason, skill.name));
    } finally {
      setBusy(null);
    }
  };

  const removeSkill = async (skill: InstalledSkill) => {
    if (!skill.plugin_id) return;
    setBusy(skill.plugin_id);
    try {
      await s.pluginManagerRemove(skill.plugin_id);
      await refresh();
    } catch (reason) {
      setError(errorLine(reason, skill.name));
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="pg apps-page" data-testid="apps-page">
      <PageHead title={t("apps.title")} sub={t("apps.sub")} />
      <div className="pg-body">
        <div className="pg-scroll apps-content">
          {error && <p className="pg-err" role="alert" data-testid="apps-error">{error}</p>}
          <section className="apps-section">
            <div className="apps-section-head"><h2>{t("apps.servers")}</h2><span>{loaded.mcp.length}</span></div>
            {loaded.mcp.length === 0 ? (
              <div className="pg-empty apps-empty"><b>{t("apps.emptyServers")}</b><span>{t("apps.emptyServersHint")}</span></div>
            ) : (
              <div className="apps-list" data-testid="apps-mcp-list">
                {loaded.mcp.map((server) => (
                  <article className="apps-row" key={server.id} data-testid={`app-${server.id}`}>
                    <div className="apps-row-main">
                      <div className="apps-title"><strong>{server.name}</strong><span className="apps-source">{server.source}</span></div>
                      <p>{server.plugin_id ? t("apps.managedByPlugin") : server.transport.type === "stdio" ? `${server.transport.command} ${server.transport.args.join(" ")}` : server.transport.url}</p>
                      {!server.plugin_id && toolTarget === server.id && (
                        <ul className="apps-tools">{tools.map((tool) => <li key={tool.name}><code>{tool.name}</code><span>{tool.description}</span></li>)}</ul>
                      )}
                    </div>
                    <div className="apps-actions">
                      <Toggle on={server.enabled} label={t("apps.enable", { name: server.name })} onChange={(value) => void toggle(server, value)} disabled={busy === server.id} testId={`app-toggle-${server.id}`} />
                      {!server.plugin_id && <button type="button" className="pg-btn" disabled={busy === server.id} onClick={() => void showTools(server)}>{toolTarget === server.id ? t("apps.hideTools") : t("apps.tools")}</button>}
                      <button type="button" className="pg-btn danger" disabled={busy === server.id} onClick={() => void remove(server)}>{server.plugin_id ? t("apps.removePlugin") : t("apps.remove")}</button>
                    </div>
                  </article>
                ))}
              </div>
            )}
          </section>

          <section className="apps-section">
            <div className="apps-section-head"><h2>{t("apps.skills")}</h2><span>{loaded.skills.length}</span></div>
            {loaded.skills.length === 0 ? (
              <div className="pg-empty apps-empty"><b>{t("apps.emptySkills")}</b><span>{t("apps.emptySkillsHint")}</span></div>
            ) : (
              <div className="apps-list">
                {loaded.skills.map((skill) => (
                  <article className="apps-row" key={`${skill.source}:${skill.name}`}>
                    <div className="apps-row-main">
                      <div className="apps-title"><strong>{skill.name}</strong><span className="apps-source">{skill.source}</span></div>
                      <p>{skill.description}</p>
                    </div>
                    {skill.plugin_id && (
                      <div className="apps-actions">
                        <Toggle on={skill.enabled} label={t("apps.enable", { name: skill.name })} onChange={(value) => void toggleSkill(skill, value)} disabled={busy === skill.plugin_id} />
                        <button type="button" className="pg-btn danger" disabled={busy === skill.plugin_id} onClick={() => void removeSkill(skill)}>{t("apps.remove")}</button>
                      </div>
                    )}
                  </article>
                ))}
              </div>
            )}
          </section>

          <section className="apps-section">
            <div className="apps-section-head"><h2>{t("apps.connectApp")}</h2></div>
            <div className="apps-gallery" data-testid="apps-presets">
              {presets.map((preset) => (
                <button type="button" className="apps-preset" key={preset.id} onClick={() => openPreset(preset)} data-testid={`apps-preset-${preset.id}`}>
                  <strong>{preset.name}</strong>
                  <span>{preset.required.length ? t("apps.requires", { fields: preset.required.join(", ") }) : t("apps.ready")}</span>
                </button>
              ))}
            </div>
          </section>
        </div>
      </div>

      {selected && (
        <div className="pl-scrim" role="presentation" onMouseDown={(event) => { if (event.target === event.currentTarget) setSelected(null); }}>
          <section className="pl-sheet apps-sheet" role="dialog" aria-modal="true" aria-labelledby="apps-sheet-title" data-testid="apps-preset-sheet">
            <div className="pl-sheet-top">
              <button className="pg-x" type="button" onClick={() => setSelected(null)} aria-label={t("page.close")}>×</button>
              <div><h2 id="apps-sheet-title">{t("apps.installTitle", { name: selected.name })}</h2><p className="pl-ds">{t("apps.installHint")}</p></div>
            </div>
            <form onSubmit={(event) => void install(event)}>
              {selected.id === "filesystem" && (
                <label className="apps-field">{t("apps.projectFolder")}<input value={folder} onChange={(event) => setFolder(event.target.value)} placeholder={t("apps.projectFolderPlaceholder")} required autoComplete="off" /></label>
              )}
              {selected.id === "github" && (
                <label className="apps-field">{t("apps.githubToken")}<input type="password" value={token} onChange={(event) => setToken(event.target.value)} required autoComplete="new-password" /></label>
              )}
              {selected.id === "custom" && (
                <>
                  <label className="apps-field">{t("apps.name")}<input value={customName} onChange={(event) => setCustomName(event.target.value)} required /></label>
                  <label className="apps-field">{t("apps.transport")}<select value={customType} onChange={(event) => setCustomType(event.target.value as "stdio" | "http")}><option value="stdio">{t("apps.command")}</option><option value="http">{t("apps.url")}</option></select></label>
                  {customType === "stdio" ? (
                    <>
                      <label className="apps-field">{t("apps.command")}<input value={command} onChange={(event) => setCommand(event.target.value)} required /></label>
                      <label className="apps-field">{t("apps.arguments")}<input value={args} onChange={(event) => setArgs(event.target.value)} /></label>
                      <label className="apps-field">{t("apps.environmentJson")}<textarea value={customEnv} onChange={(event) => setCustomEnv(event.target.value)} rows={2} /></label>
                    </>
                  ) : (
                    <>
                      <label className="apps-field">{t("apps.serverUrl")}<input type="url" value={url} onChange={(event) => setUrl(event.target.value)} required /></label>
                      <label className="apps-field">{t("apps.headersJson")}<textarea value={headers} onChange={(event) => setHeaders(event.target.value)} rows={2} /></label>
                    </>
                  )}
                </>
              )}
              {error && <p className="pg-err" role="alert">{error}</p>}
              <div className="pl-sheet-btns">
                <button type="button" className="pg-btn" onClick={() => setSelected(null)}>{t("page.cancel")}</button>
                <button type="submit" className="pg-btn pri" disabled={busy === "install" || (selected.id === "github" && !token.trim()) || (selected.id === "filesystem" && !folder.trim()) || (selected.id === "custom" && !customName.trim())}>
                  {busy === "install" ? t("apps.installing") : t("apps.install")}
                </button>
              </div>
            </form>
          </section>
        </div>
      )}
    </div>
  );
}
