import { useEffect, useState } from "react";
import { capriApi } from "../lib/capriApi";
import { configuredTeam, TEAM_SETTINGS_EVENT, type TeamSettingsView } from "./types";
import "./team.css";

export function setThreadShared(threadId: string, shared: boolean): Promise<{ shared: boolean }> {
  return capriApi<{ shared: boolean }>(
    "PUT",
    `/api/threads/${encodeURIComponent(threadId)}/share`,
    { shared },
  );
}

export function TeamShareToggle({
  threadId,
  shared,
}: {
  threadId: string;
  shared: boolean;
}) {
  return <TeamShareToggleForThread key={threadId} threadId={threadId} shared={shared} />;
}

export function teamShareChecked(
  optimistic: { threadId: string; shared: boolean } | null,
  threadId: string,
  shared: boolean,
): boolean {
  return optimistic?.threadId === threadId ? optimistic.shared : shared;
}

function TeamShareToggleForThread({
  threadId,
  shared,
}: {
  threadId: string;
  shared: boolean;
}) {
  const [visible, setVisible] = useState(false);
  const [optimistic, setOptimistic] = useState<{ threadId: string; shared: boolean } | null>(null);
  const checked = teamShareChecked(optimistic, threadId, shared);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    setOptimistic(null);
  }, [shared]);

  useEffect(() => {
    let active = true;
    const refresh = () => {
      void capriApi<TeamSettingsView>("GET", "/api/team/settings")
        .then((settings) => active && setVisible(configuredTeam(settings)))
        .catch(() => active && setVisible(false));
    };
    refresh();
    window.addEventListener(TEAM_SETTINGS_EVENT, refresh);
    return () => {
      active = false;
      window.removeEventListener(TEAM_SETTINGS_EVENT, refresh);
    };
  }, []);

  const toggle = async (next: boolean) => {
    if (busy) return;
    setBusy(true);
    setError("");
    setOptimistic({ threadId, shared: next });
    try {
      const result = await setThreadShared(threadId, next);
      setOptimistic({ threadId, shared: result.shared });
    } catch (reason) {
      setOptimistic(null);
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };

  if (!visible) return null;
  return (
    <label className="team-share-toggle" title={error || "Share this thread with your team"}>
      <input
        type="checkbox"
        aria-label="Share with team"
        checked={checked}
        disabled={busy}
        onChange={(event) => void toggle(event.target.checked)}
      />
      <span>Share with team</span>
    </label>
  );
}
