import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { capriApi } from "../../lib/capriApi";
import { getStore } from "../../state/store";

type Provider = {
  id: string;
  kind: "openai" | "anthropic" | "cli";
  name: string;
  enabled: boolean;
  base_url: string | null;
  has_key: boolean;
  models: string[];
};

type Draft = { kind: "openai" | "anthropic"; name: string; enabled: boolean; base_url: string; api_key: string; models: string };
const blank: Draft = { kind: "openai", name: "", enabled: true, base_url: "", api_key: "", models: "" };

export async function refreshBotsAfterProviderMutation(change: () => Promise<unknown>): Promise<void> {
  await change();
  await getStore().actions.reloadBots();
}

export function ProvidersPage() {
  const [providers, setProviders] = useState<Provider[]>([]);
  const [draft, setDraft] = useState<Draft>(blank);
  const [editing, setEditing] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const load = async () => setProviders((await capriApi<Provider[]>("GET", "/api/providers")).filter((provider) => provider.kind !== "cli"));
  useEffect(() => { void load().catch((reason: unknown) => setError(String(reason))); }, []);
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) => setDraft((current) => ({ ...current, [key]: value }));
  const save = async () => {
    setBusy(true);
    setError("");
    try {
      const body = {
        kind: draft.kind,
        name: draft.name.trim(),
        enabled: draft.enabled,
        base_url: draft.base_url.trim(),
        models: draft.models.split(",").map((model) => model.trim()).filter(Boolean),
        ...(draft.api_key.trim() ? { api_key: draft.api_key } : {}),
      };
      await refreshBotsAfterProviderMutation(() =>
        editing
          ? capriApi("PATCH", `/api/providers/${encodeURIComponent(editing)}`, body)
          : capriApi("POST", "/api/providers", body),
      );
      setDraft(blank);
      setEditing(null);
      await load();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };
  const edit = (provider: Provider) => {
    setEditing(provider.id);
    setDraft({
      kind: provider.kind === "anthropic" ? "anthropic" : "openai",
      name: provider.name,
      enabled: provider.enabled,
      base_url: provider.base_url ?? "",
      api_key: "",
      models: provider.models.join(", "),
    });
  };
  const remove = async (provider: Provider) => {
    setError("");
    try {
      await capriApi("DELETE", `/api/providers/${encodeURIComponent(provider.id)}`);
      await load();
    } catch (reason) {
      setError(String(reason));
    }
  };
  const refresh = async (provider: Provider) => {
    setError("");
    try {
      await capriApi("POST", `/api/providers/${encodeURIComponent(provider.id)}/models`);
      await load();
    } catch (reason) {
      setError(String(reason));
    }
  };
  const toggle = async (provider: Provider) => {
    setError("");
    try {
      await refreshBotsAfterProviderMutation(() =>
        capriApi("PATCH", `/api/providers/${encodeURIComponent(provider.id)}`, { enabled: !provider.enabled }),
      );
      await load();
    } catch (reason) {
      setError(String(reason));
    }
  };
  const clearKey = async () => {
    if (!editing) return;
    setError("");
    try {
      await capriApi("PATCH", `/api/providers/${encodeURIComponent(editing)}`, { api_key: "" });
      await load();
    } catch (reason) {
      setError(String(reason));
    }
  };
  const editedProvider = providers.find((provider) => provider.id === editing);
  return (
    <div className="st-page st-wide" data-testid="providers-page">
      <div className="st-gh">{t("provider.title")}</div>
      {error && <p role="alert" className="st-upd-note err">{error}</p>}
      <div className="st-grp">
        <div className="st-row"><div className="st-k"><b>{t("provider.kind")}</b></div><div className="st-v"><select className="bots-q" aria-label={t("provider.kind")} value={draft.kind} onChange={(event) => set("kind", event.target.value as Draft["kind"])}><option value="openai">{t("provider.openaiCompatible")}</option><option value="anthropic">{t("provider.anthropic")}</option></select></div></div>
        <div className="st-row"><div className="st-k"><b>{t("provider.name")}</b></div><div className="st-v"><input className="bots-q" aria-label={t("provider.name")} value={draft.name} onChange={(event) => set("name", event.target.value)} /></div></div>
        <div className="st-row"><div className="st-k"><b>{t("provider.baseUrl")}</b></div><div className="st-v"><input className="bots-q" aria-label={t("provider.baseUrl")} type="url" value={draft.base_url} onChange={(event) => set("base_url", event.target.value)} /></div></div>
        <div className="st-row"><div className="st-k"><b>{t("provider.apiKey")}</b><span>{editing ? (editedProvider?.has_key ? t("provider.keySet") : t("provider.keyNotSet")) : t("provider.writeOnly")}</span></div><div className="st-v st-pair"><input className="bots-q" aria-label={t("provider.apiKey")} type="password" autoComplete="new-password" value={draft.api_key} onChange={(event) => set("api_key", event.target.value)} />{editing && editedProvider?.has_key && <button className="st-btn" type="button" onClick={() => void clearKey()}>{t("provider.clearKey")}</button>}</div></div>
        <div className="st-row"><div className="st-k"><b>{t("provider.models")}</b><span>{t("provider.modelsHint")}</span></div><div className="st-v"><input className="bots-q" aria-label={t("provider.models")} value={draft.models} onChange={(event) => set("models", event.target.value)} /></div></div>
        <div className="st-row"><div className="st-k"><b>{t("provider.enabled")}</b></div><div className="st-v"><label><input type="checkbox" checked={draft.enabled} onChange={(event) => set("enabled", event.target.checked)} /> {draft.enabled ? t("provider.enabledOn") : t("provider.enabledOff")}</label></div></div>
        <div className="st-row"><div className="st-k" /><div className="st-v st-pair"><button className="st-btn" type="button" disabled={busy || !draft.name.trim() || !draft.base_url.trim()} onClick={() => void save()}>{editing ? t("provider.save") : t("provider.add")}</button>{editing && <button className="st-btn" type="button" onClick={() => { setDraft(blank); setEditing(null); }}>{t("provider.cancel")}</button>}</div></div>
      </div>
      <div className="st-gh">{t("provider.configured")}</div>
      <div className="st-grp">
        {providers.map((provider) => (
          <div className="st-row" key={provider.id}>
            <div className="st-k"><b>{provider.name}</b><span>{provider.base_url} · {provider.models.join(", ") || t("provider.noModels")} · {provider.has_key ? t("provider.keySet") : t("provider.keyNotSet")}</span></div>
            <div className="st-v st-pair"><label><input type="checkbox" aria-label={`${t("provider.enabled")} ${provider.name}`} checked={provider.enabled} onChange={() => void toggle(provider)} /> {t("provider.enabled")}</label><button className="st-btn" type="button" onClick={() => void refresh(provider)}>{t("provider.refresh")}</button><button className="st-btn" type="button" onClick={() => edit(provider)}>{t("provider.edit")}</button><button className="st-btn" type="button" onClick={() => void remove(provider)}>{t("provider.delete")}</button></div>
          </div>
        ))}
        {!providers.length && <div className="st-row"><div className="st-k"><span>{t("provider.empty")}</span></div></div>}
      </div>
    </div>
  );
}
