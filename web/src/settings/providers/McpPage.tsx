import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { capriApi } from "../../lib/capriApi";

type Transport =
  | { type: "stdio"; command: string; args: string[]; env_keys: string[] }
  | { type: "http"; url: string; header_keys: string[] };
type Server = { id: string; name: string; enabled: boolean; transport: Transport };
type Draft = { name: string; enabled: boolean; type: "stdio" | "http"; endpoint: string; args: string; values: string };
const blank: Draft = { name: "", enabled: true, type: "stdio", endpoint: "", args: "[]", values: "" };

export function McpPage() {
  const [servers, setServers] = useState<Server[]>([]);
  const [draft, setDraft] = useState<Draft>(blank);
  const [editing, setEditing] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const load = async () => setServers(await capriApi<Server[]>("GET", "/api/mcp"));
  useEffect(() => { void load().catch((reason: unknown) => setError(String(reason))); }, []);
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) => setDraft((current) => ({ ...current, [key]: value }));
  const transport = () => {
    const args = JSON.parse(draft.args) as unknown;
    if (!Array.isArray(args) || args.some((arg) => typeof arg !== "string")) throw new Error(t("mcp.argsInvalid"));
    const values = draft.values.trim() ? JSON.parse(draft.values) as unknown : {};
    if (!values || typeof values !== "object" || Array.isArray(values) || Object.values(values).some((value) => typeof value !== "string")) {
      throw new Error(t("mcp.valuesInvalid"));
    }
    const fields = draft.type === "stdio"
      ? { type: "stdio", command: draft.endpoint.trim(), args }
      : { type: "http", url: draft.endpoint.trim() };
    if (editing && !draft.values.trim()) return fields;
    return draft.type === "stdio" ? { ...fields, env: values } : { ...fields, headers: values };
  };
  const save = async () => {
    setBusy(true);
    setError("");
    try {
      const body = { name: draft.name.trim(), enabled: draft.enabled, transport: transport() };
      if (editing) await capriApi("PATCH", `/api/mcp/${encodeURIComponent(editing)}`, body);
      else await capriApi("POST", "/api/mcp", body);
      setDraft(blank);
      setEditing(null);
      await load();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };
  const edit = (server: Server) => {
    setEditing(server.id);
    setDraft(server.transport.type === "stdio"
      ? { name: server.name, enabled: server.enabled, type: "stdio", endpoint: server.transport.command, args: JSON.stringify(server.transport.args, null, 2), values: "" }
      : { name: server.name, enabled: server.enabled, type: "http", endpoint: server.transport.url, args: "[]", values: "" });
  };
  const toggle = async (server: Server) => {
    try {
      await capriApi("PATCH", `/api/mcp/${encodeURIComponent(server.id)}`, { enabled: !server.enabled });
      await load();
    } catch (reason) {
      setError(String(reason));
    }
  };
  const remove = async (server: Server) => {
    try {
      await capriApi("DELETE", `/api/mcp/${encodeURIComponent(server.id)}`);
      await load();
    } catch (reason) {
      setError(String(reason));
    }
  };
  return (
    <div className="st-page st-wide" data-testid="mcp-page">
      <div className="st-gh">{t("mcp.title")}</div>
      {error && <p role="alert" className="st-upd-note err">{error}</p>}
      <div className="st-grp">
        <div className="st-row"><div className="st-k"><b>{t("mcp.name")}</b></div><div className="st-v"><input className="bots-q" aria-label={t("mcp.name")} value={draft.name} onChange={(event) => set("name", event.target.value)} /></div></div>
        <div className="st-row"><div className="st-k"><b>{t("mcp.transport")}</b></div><div className="st-v"><select className="bots-q" aria-label={t("mcp.transport")} value={draft.type} onChange={(event) => set("type", event.target.value as Draft["type"])}><option value="stdio">{t("mcp.stdio")}</option><option value="http">{t("mcp.http")}</option></select></div></div>
        <div className="st-row"><div className="st-k"><b>{draft.type === "stdio" ? t("mcp.command") : t("mcp.url")}</b></div><div className="st-v"><input className="bots-q" aria-label={draft.type === "stdio" ? t("mcp.command") : t("mcp.url")} value={draft.endpoint} onChange={(event) => set("endpoint", event.target.value)} /></div></div>
        {draft.type === "stdio" && <div className="st-row"><div className="st-k"><b>{t("mcp.arguments")}</b><span>{t("mcp.argsHint")}</span></div><div className="st-v"><textarea className="bots-q mcp-json" aria-label={t("mcp.arguments")} rows={2} value={draft.args} onChange={(event) => set("args", event.target.value)} /></div></div>}
        <div className="st-row"><div className="st-k"><b>{draft.type === "stdio" ? t("mcp.environment") : t("mcp.headers")}</b><span>{editing ? t("mcp.preserveValues") : t("mcp.jsonHint")}</span></div><div className="st-v"><textarea className="bots-q mcp-json" aria-label={draft.type === "stdio" ? t("mcp.environment") : t("mcp.headers")} rows={3} value={draft.values} onChange={(event) => set("values", event.target.value)} /></div></div>
        <div className="st-row"><div className="st-k"><b>{t("mcp.enabled")}</b></div><div className="st-v"><input type="checkbox" checked={draft.enabled} onChange={(event) => set("enabled", event.target.checked)} /></div></div>
        <div className="st-row"><div className="st-k" /><div className="st-v st-pair"><button className="st-btn" type="button" disabled={busy || !draft.name.trim() || !draft.endpoint.trim()} onClick={() => void save()}>{editing ? t("provider.save") : t("provider.add")}</button>{editing && <button className="st-btn" type="button" onClick={() => { setDraft(blank); setEditing(null); }}>{t("provider.cancel")}</button>}</div></div>
      </div>
      <div className="st-gh">{t("mcp.configured")}</div>
      <div className="st-grp">
        {servers.map((server) => <div className="st-row" key={server.id}>
          <div className="st-k"><b>{server.name}</b><span>{server.transport.type === "stdio" ? `${server.transport.command} · ${t("mcp.environmentKeys", { count: server.transport.env_keys.length })}` : `${server.transport.url} · ${t("mcp.headerCount", { count: server.transport.header_keys.length })}`}</span></div>
          <div className="st-v st-pair"><label><input type="checkbox" checked={server.enabled} onChange={() => void toggle(server)} /> {t("mcp.enabled")}</label><button className="st-btn" type="button" onClick={() => edit(server)}>{t("provider.edit")}</button><button className="st-btn" type="button" onClick={() => void remove(server)}>{t("provider.delete")}</button></div>
        </div>)}
        {!servers.length && <div className="st-row"><div className="st-k"><span>{t("mcp.empty")}</span></div></div>}
      </div>
    </div>
  );
}
