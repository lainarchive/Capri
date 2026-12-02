import { useCallback, useEffect, useState } from "react";
import { capriApi } from "../lib/capriApi";
import { useStore } from "../state/store";
import { configuredTeam, TEAM_SETTINGS_EVENT, type TeamSettingsView, type TeamThreadSummary } from "./types";
import "./team.css";

export function TeamSidebarSection() {
  const s = useStore();
  const [visible, setVisible] = useState(false);
  const [threads, setThreads] = useState<TeamThreadSummary[]>([]);

  const refresh = useCallback(async () => {
    try {
      const settings = await capriApi<TeamSettingsView>("GET", "/api/team/settings");
      const configured = configuredTeam(settings);
      setVisible(configured);
      if (!configured) {
        setThreads([]);
        return;
      }
      setThreads(await capriApi<TeamThreadSummary[]>("GET", "/api/team/threads"));
    } catch {
      setVisible(false);
      setThreads([]);
    }
  }, []);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), 4_000);
    window.addEventListener(TEAM_SETTINGS_EVENT, refresh);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener(TEAM_SETTINGS_EVENT, refresh);
    };
  }, [refresh]);

  if (!visible) return null;
  return (
    <section className="team-sidebar" data-testid="team-sidebar">
      <div className="team-sidebar-title">Team</div>
      <nav aria-label="Team threads">
        {threads.map((thread) => (
          <button
            className={`team-sidebar-row${s.ui.view === "team-thread" && s.ui.teamThread === thread.id ? " on" : ""}`}
            key={thread.id}
            type="button"
            aria-current={s.ui.view === "team-thread" && s.ui.teamThread === thread.id ? "page" : undefined}
            onClick={() => s.openTeamThread(thread.id)}
          >
            <b>{thread.title || "Untitled thread"}</b>
            <small>{thread.owner}</small>
          </button>
        ))}
      </nav>
    </section>
  );
}
