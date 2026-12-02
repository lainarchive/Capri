import { useEffect, useState, type FormEvent } from "react";
import { capriApi } from "../lib/capriApi";
import { TEAM_SETTINGS_EVENT, type TeamSettingsView } from "./types";
import "./team.css";

const EMPTY: TeamSettingsView = {
  server_url: "",
  display_name: "",
  has_token: false,
  shared_count: 0,
  unshared: 0,
};

function normalizedTeamServerUrl(value: string): string {
  try {
    return new URL(value.trim()).href;
  } catch {
    return value.trim();
  }
}

export function teamServerChangeWarning(serverUrl: string, savedServerUrl: string, sharedCount: number): string {
  return sharedCount > 0 && normalizedTeamServerUrl(serverUrl) !== normalizedTeamServerUrl(savedServerUrl)
    ? `Changing the server turns off sharing for ${sharedCount} threads.`
    : "";
}

export function teamSettingsSaveStatus(unshared: number): string {
  return unshared > 0 ? `Sharing turned off for ${unshared} threads.` : "Team settings saved.";
}

export function TeamServerChangeWarning({
  serverUrl,
  savedServerUrl,
  sharedCount,
}: {
  serverUrl: string;
  savedServerUrl: string;
  sharedCount: number;
}) {
  const message = teamServerChangeWarning(serverUrl, savedServerUrl, sharedCount);
  return message ? <span className="team-settings-warning" role="status">{message}</span> : null;
}

export async function saveTeamSettings(server_url: string, token: string, display_name: string) {
  const saved = await capriApi<TeamSettingsView>("PUT", "/api/team/settings", {
    server_url,
    token,
    display_name,
  });
  if (typeof window !== "undefined") window.dispatchEvent(new Event(TEAM_SETTINGS_EVENT));
  return saved;
}

export function testTeamSettings(server_url: string, token: string) {
  return capriApi("POST", "/api/team/test", { server_url, token });
}

export function TeamSettingsPage() {
  const [settings, setSettings] = useState(EMPTY);
  const [savedServerUrl, setSavedServerUrl] = useState("");
  const [token, setToken] = useState("");
  const [status, setStatus] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let active = true;
    void capriApi<TeamSettingsView>("GET", "/api/team/settings")
      .then((value) => {
        if (!active) return;
        setSettings(value);
        setSavedServerUrl(value.server_url);
      })
      .catch((reason) => active && setError(String(reason)));
    return () => {
      active = false;
    };
  }, []);

  const save = async (event?: FormEvent) => {
    event?.preventDefault();
    if (busy) return;
    setBusy(true);
    setStatus("");
    setError("");
    try {
      const saved = await saveTeamSettings(settings.server_url, token, settings.display_name);
      setSettings(saved);
      setSavedServerUrl(saved.server_url);
      setToken("");
      setStatus(teamSettingsSaveStatus(saved.unshared));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };

  const test = async () => {
    if (busy) return;
    setBusy(true);
    setStatus("");
    setError("");
    try {
      await testTeamSettings(settings.server_url, token);
      setStatus("Connection successful.");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="st-page team-settings" data-testid="team-settings-page">
      <div className="st-title"><div><b>Team</b><span>Share threads with teammates.</span></div></div>
      <form onSubmit={(event) => void save(event)}>
        <div className="st-gh st-gh0">Connection</div>
        <div className="st-grp team-settings-fields">
          <label>
            <span>Server URL</span>
            <input
              type="url"
              value={settings.server_url}
              onChange={(event) => setSettings((current) => ({ ...current, server_url: event.target.value }))}
              placeholder="https://team.example"
              autoComplete="url"
            />
          </label>
          <TeamServerChangeWarning
            serverUrl={settings.server_url}
            savedServerUrl={savedServerUrl}
            sharedCount={settings.shared_count}
          />
          <label>
            <span>Token</span>
            <input
              type="password"
              value={token}
              onChange={(event) => setToken(event.target.value)}
              placeholder={settings.has_token ? "Saved; leave blank to keep" : "Team token"}
              autoComplete="new-password"
            />
          </label>
          <label>
            <span>Display name</span>
            <input
              type="text"
              value={settings.display_name}
              onChange={(event) => setSettings((current) => ({ ...current, display_name: event.target.value }))}
              autoComplete="name"
            />
          </label>
        </div>
        <div className="team-settings-actions">
          <button className="st-btn" type="submit" disabled={busy}>Save</button>
          <button className="st-btn" type="button" disabled={busy || (!settings.has_token && !token)} onClick={() => void test()}>Test</button>
          {busy && <span role="status">Working…</span>}
          {status && <span role="status">{status}</span>}
          {error && <span role="alert">{error}</span>}
        </div>
      </form>
    </section>
  );
}
