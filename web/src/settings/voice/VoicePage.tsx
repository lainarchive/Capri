import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { capriApi } from "../../lib/capriApi";

type Provider = {
  id: string;
  kind: "openai" | "anthropic" | "cli";
  name: string;
  enabled: boolean;
  base_url: string | null;
};
type VoiceSettings = { provider_id: string | null; model: string };

export function saveVoiceSettings(providerId: string, model: string) {
  return capriApi<VoiceSettings>("PATCH", "/api/settings/voice", {
    provider_id: providerId || null,
    model: model.trim() || "whisper-1",
  });
}

export function VoicePage() {
  const [providers, setProviders] = useState<Provider[]>([]);
  const [providerId, setProviderId] = useState("");
  const [model, setModel] = useState("whisper-1");
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let current = true;
    void Promise.all([
      capriApi<Provider[]>("GET", "/api/providers"),
      capriApi<VoiceSettings>("GET", "/api/settings/voice"),
    ]).then(
      ([listed, settings]) => {
        if (!current) return;
        setProviders(listed);
        setProviderId(settings.provider_id ?? "");
        setModel(settings.model || "whisper-1");
      },
      (reason: unknown) => current && setError(String(reason)),
    );
    return () => {
      current = false;
    };
  }, []);
  const compatible = providers.filter((provider) => provider.enabled && provider.kind === "openai" && provider.base_url);
  const save = async () => {
    setBusy(true);
    setError("");
    setSaved(false);
    try {
      const settings = await saveVoiceSettings(providerId, model);
      setProviderId(settings.provider_id ?? "");
      setModel(settings.model);
      setSaved(true);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="st-page st-wide" data-testid="voice-settings-page">
      <div className="st-gh">{t("voice.title")}</div>
      {error && <p role="alert" className="st-upd-note err">{error}</p>}
      <div className="st-grp">
        <label className="st-row">
          <div className="st-k"><b>{t("voice.provider")}</b><span>{t("voice.providerHint")}</span></div>
          <div className="st-v">
            <select className="bots-q" aria-label={t("voice.provider")} value={providerId} onChange={(event) => { setProviderId(event.target.value); setSaved(false); }}>
              <option value="">{t("voice.notConfigured")}</option>
              {compatible.map((provider) => <option key={provider.id} value={provider.id}>{provider.name}</option>)}
            </select>
          </div>
        </label>
        <label className="st-row">
          <div className="st-k"><b>{t("voice.model")}</b><span>{t("voice.modelHint")}</span></div>
          <div className="st-v"><input className="bots-q" aria-label={t("voice.model")} value={model} onChange={(event) => { setModel(event.target.value); setSaved(false); }} /></div>
        </label>
        <div className="st-row">
          <div className="st-k" />
          <div className="st-v st-pair">
            <button className="st-btn" type="button" disabled={busy || !model.trim()} onClick={() => void save()}>{busy ? t("voice.saving") : t("voice.save")}</button>
            {saved && <span role="status">{t("voice.saved")}</span>}
          </div>
        </div>
      </div>
    </div>
  );
}
