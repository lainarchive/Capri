import { useEffect, useState } from "react";
import { capriApi } from "../../lib/capriApi";
import { t } from "../../i18n";
import { DEVIN_SETTINGS_EVENT, type DevinSettingsView } from "../../devin/types";
import "../settings.css";
import "../../devin/devin.css";

type DevinSettingsDraft = Pick<DevinSettingsView, "org_id" | "bot_id" | "session_id">;
type DevinField = keyof DevinSettingsDraft | "api_key";

const EMPTY: DevinSettingsView = { org_id: "", bot_id: "", session_id: "", has_key: false };

export function saveDevinSettings(settings: DevinSettingsDraft, apiKey: string): Promise<DevinSettingsView> {
  const { org_id, bot_id, session_id } = settings;
  return capriApi<DevinSettingsView>("PUT", "/api/settings/devin", {
    org_id,
    bot_id,
    session_id,
    ...(apiKey ? { api_key: apiKey } : {}),
  });
}

export function clearDevinKey(settings: DevinSettingsDraft): Promise<DevinSettingsView> {
  const { org_id, bot_id, session_id } = settings;
  return capriApi<DevinSettingsView>("PUT", "/api/settings/devin", { org_id, bot_id, session_id, api_key: "" });
}

export function DevinSettingsFields({
  settings,
  apiKey,
  busy = false,
  onChange = () => {},
  onSave = () => {},
  onClear = () => {},
}: {
  settings: DevinSettingsView;
  apiKey: string;
  busy?: boolean;
  onChange?: (field: DevinField, value: string) => void;
  onSave?: () => void;
  onClear?: () => void;
}) {
  return (
    <>
      <div className="st-gh">{t("devin.title")}</div>
      <div className="st-grp">
        <label className="st-row">
          <div className="st-k"><b>{t("devin.apiKey")}</b></div>
          <div className="st-v">
            <input
              className="bots-q"
              type="password"
              autoComplete="new-password"
              aria-label={t("devin.apiKey")}
              value={apiKey}
              onChange={(event) => onChange("api_key", event.target.value)}
            />
            {settings.has_key && <span className="devin-key-status" role="status">{t("devin.saved")}</span>}
          </div>
        </label>
        <label className="st-row">
          <div className="st-k"><b>{t("devin.orgId")}</b></div>
          <div className="st-v">
            <input className="bots-q" aria-label={t("devin.orgId")} value={settings.org_id} onChange={(event) => onChange("org_id", event.target.value)} />
          </div>
        </label>
        <label className="st-row">
          <div className="st-k"><b>{t("devin.botId")}</b></div>
          <div className="st-v">
            <input className="bots-q" aria-label={t("devin.botId")} value={settings.bot_id} onChange={(event) => onChange("bot_id", event.target.value)} />
          </div>
        </label>
        <label className="st-row">
          <div className="st-k"><b>{t("devin.sessionId")}</b></div>
          <div className="st-v">
            <input className="bots-q" aria-label={t("devin.sessionId")} value={settings.session_id} onChange={(event) => onChange("session_id", event.target.value)} />
          </div>
        </label>
        <div className="st-row">
          <div className="st-k" />
          <div className="st-v devin-actions">
            <button className="st-btn" type="button" disabled={busy} onClick={onSave}>{t("devin.save")}</button>
            {settings.has_key && <button className="st-btn" type="button" disabled={busy} onClick={onClear}>{t("devin.clear")}</button>}
          </div>
        </div>
      </div>
      <p className="devin-help">
        {t("devin.helpPrefix")}{" "}
        <a href="https://docs.devin.ai/api-reference/personal-access-tokens" target="_blank" rel="noreferrer">
          docs.devin.ai/api-reference/personal-access-tokens
        </a>
        {t("devin.helpSuffix")}
      </p>
    </>
  );
}

export function DevinPage() {
  const [settings, setSettings] = useState(EMPTY);
  const [apiKey, setApiKey] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    void capriApi<DevinSettingsView>("GET", "/api/settings/devin").then(
      (value) => live && setSettings(value),
      (reason: unknown) => live && setError(String(reason)),
    );
    return () => {
      live = false;
    };
  }, []);

  const save = async () => {
    setBusy(true);
    setError("");
    try {
      setSettings(await saveDevinSettings(settings, apiKey));
      setApiKey("");
      window.dispatchEvent(new Event(DEVIN_SETTINGS_EVENT));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };
  const clear = async () => {
    setBusy(true);
    setError("");
    try {
      setSettings(await clearDevinKey(settings));
      setApiKey("");
      window.dispatchEvent(new Event(DEVIN_SETTINGS_EVENT));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };
  const change = (field: DevinField, value: string) => {
    if (field === "api_key") setApiKey(value);
    else setSettings((current) => ({ ...current, [field]: value }));
  };

  return (
    <div className="st-page st-wide devin-settings" data-testid="devin-settings-page">
      {error && <p role="alert" className="st-upd-note err">{error}</p>}
      <DevinSettingsFields settings={settings} apiKey={apiKey} busy={busy} onChange={change} onSave={() => void save()} onClear={() => void clear()} />
    </div>
  );
}
