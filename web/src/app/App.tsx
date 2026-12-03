import { lazy, Suspense, useEffect, useMemo, useState } from "react";
import "../theme/tokens.css";
import "../theme/base.css";
import "./app.css";
import { getStore, useStore } from "../state/store";
import { slots } from "../features";
import { MentionContext, type Mentions } from "../chat/parts/Mention";
import { botResolver } from "../chat/parts/mentions";
import { Chat } from "../chat/Chat";
import { Sidebar } from "../sidebar/Sidebar";
import { CodexSidebar } from "../sidebar/CodexSidebar";
import { BotRail } from "../sidebar/BotRail";
import { MissionControl } from "../mission/MissionControl";
import { CommandPalette } from "../palette/CommandPalette";
import { DetailsFallback } from "./DetailsFallback";
import { PanelResizer } from "./PanelResizer";
import { TermMenu } from "../sessions/term/TermMenu";
import { SettingsView } from "./SettingsView";
import { LocalPluginsPage } from "../pages/LocalPluginsPage";
import { AutomationsPage } from "../pages/Automations";
import { AppsPage } from "../apps/AppsPage";
import { useLookAttributes, useBackground, useReducedTransparencyAttribute, useThemeAttribute, useVSCodeTheme } from "./theme";
import { useShortcuts } from "./shortcuts";
import { useAsksBadge } from "./badge";
import { startPower } from "../lib/power";
import { setTerminalCwd, useTermPanel } from "../terminal/state";
import { RestorePicker } from "./RestorePicker";
import { openNewChatMenu } from "../sessions/SessionsSection";
import { t } from "../i18n";
import { MenuIcon } from "../ui";
import { SetupWizard } from "../setup/SetupWizard";
import { DevinChat } from "../devin/DevinChat";
import { TeamThreadView } from "../team/TeamThreadView";

// The terminal view (and xterm with it) loads when a session is first opened.
const SessionView = lazy(() => import("../sessions/SessionView").then((m) => ({ default: m.SessionView })));
const SessionPanel = lazy(() => import("../sessions/SessionPlans").then((m) => ({ default: m.SessionPanel })));
// The bottom terminal panel (Ctrl+`) loads the first time it opens, then stays mounted so hidden shells keep running.
const TerminalPanel = lazy(() => import("../terminal/Panel").then((m) => ({ default: m.TerminalPanel })));

export function App() {
  const s = useStore();
  const [drawer, setDrawer] = useState(false);
  useThemeAttribute(s.ui.theme);
  useLookAttributes(s.ui.look);
  useBackground(s.ui.look.background);
  useReducedTransparencyAttribute(s.ui.look.reduceTransparency);
  useVSCodeTheme();
  useShortcuts();
  useAsksBadge();
  const term = useTermPanel();
  useEffect(() => {
    void startPower();
  }, []);
  useEffect(() => {
    if (s.ui.view !== "mission" && s.ui.missionPanelOpen !== null) s.restoreMissionPanel();
  }, [s.ui.view, s.ui.missionPanelOpen, s.restoreMissionPanel]);

  const bot = s.bots.find((b) => b.name === s.selectedBot) ?? null;
  const view = s.ui.view === "mission" && !s.ui.look.missionControl ? "chat" : s.ui.view;
  const DetailsPanel = slots.detailsPanel;
  // a new question of this bot turns an open panel to Needs you (a closed one stays closed)
  // the terminal panel's next tab starts in the open thread's folder (the bot's main chat: home)
  const threadCwd = s.ui.view === "chat" && bot && s.ui.thread ? ((s.threads[bot.name] ?? []).find((r) => r.thread === s.ui.thread)?.cwd ?? null) : null;
  const threadPort = s.ui.view === "chat" && bot && s.ui.thread ? ((s.threads[bot.name] ?? []).find((r) => r.thread === s.ui.thread)?.port ?? null) : null;
  useEffect(() => setTerminalCwd(threadCwd, threadPort), [threadCwd, threadPort]);
  // `@name` in any chat text opens that bot's chat; the open chat's own bot is not a link
  const current = s.ui.view === "chat" ? s.selectedBot : null;
  const mentions = useMemo<Mentions>(() => {
    const names = new Map(s.bots.map((b) => [b.name, b.display_name || b.name]));
    return {
      resolve: botResolver(s.bots),
      nameOf: (b) => names.get(b) ?? b,
      current,
      open: (b) => {
        const st = getStore();
        if (st.getState().ui.panelMax) st.actions.setPanelMax(false);
        void st.actions.selectBot(b);
      },
    };
  }, [s.bots, current]);
  // a bot's chat shows its Details and Plans; a SESSIONS chat shows Plans for that session alone
  // on a server (rule 47) a session of this computer has no Plans panel: its agent's records are here, not there
  const onSession = s.ui.view === "session" && !!s.ui.session;
  const sessionPlans = s.supports("runs.list") && s.supports("runs.get") && s.supports("runs.cli");
  const panelOpen = s.ui.view !== "devin" && s.ui.view !== "team-thread" && s.ui.panelOpen && (onSession ? sessionPlans : !!bot);
  // maximised in place: the panel takes the chat column's room; the chat stays mounted (draft, scroll, stream)
  const panelMax = panelOpen && !onSession && s.ui.panelMax;
  const close = () => s.togglePanel(false);

  return (
    <MentionContext.Provider value={mentions}>
    <div className={`window${panelOpen ? " panel-open" : ""}${panelMax ? " panel-max" : ""}${drawer ? " drawer-open" : ""}`} data-testid="window" lang={s.ui.lang}>
      <div
        className="side-slot"
        id="thread-sidebar"
        onClickCapture={(event) => {
          if (event.target instanceof Element && event.target.closest("button, a")) setDrawer(false);
        }}
      >
        {s.ui.look.layout === "rail" ? <BotRail /> : s.ui.look.layout === "codex" ? <CodexSidebar /> : <Sidebar />}
      </div>
      {drawer && <button className="mobile-scrim" type="button" aria-label={t("nav.closeThreads")} onClick={() => setDrawer(false)} />}
      <main className="main" inert={panelMax} aria-hidden={panelMax || undefined}>
        <button
          className="mobile-menu"
          type="button"
          aria-label={t("nav.threads")}
          aria-expanded={drawer}
          aria-controls="thread-sidebar"
          onClick={() => setDrawer((open) => !open)}
        >
          <MenuIcon />
        </button>
        {view === "devin" ? <DevinChat /> : view === "team-thread" ? <TeamThreadView /> : view === "settings" ? <SettingsView /> : view === "mission" ? <MissionControl /> : view === "plugins" ? <LocalPluginsPage /> : view === "apps" ? <AppsPage /> : view === "automations" ? <AutomationsPage /> : view === "session" ? (
          <Suspense fallback={null}>
            <SessionView />
          </Suspense>
        ) : view === "chat" && bot ? (
          <Chat />
        ) : (
          <div className="agent-start" data-testid="agent-start">
            <span className="agent-start-mark" aria-hidden="true">C</span>
            <h1>{t("app.empty.title")}</h1>
            <p>{t("app.empty.body")}</p>
            <button type="button" onClick={() => openNewChatMenu()}>{t("app.empty.newChat")}</button>
          </div>
        )}
        {term.mounted && (
          <Suspense fallback={null}>
            <TerminalPanel />
          </Suspense>
        )}
        <TermMenu />
        {/* after an unclean end: which saved terminals come back (restoreAsk.ts) */}
        <RestorePicker />
      </main>
      {/* inert while closed: the off-screen panel takes no focus and no clicks */}
      <aside className="details" aria-hidden={!panelOpen} inert={!panelOpen} data-testid="details">
        <PanelResizer open={panelOpen} tab={onSession ? "runs" : s.ui.panelTab} max={panelMax} />
        {onSession ? (
          // mounted only while open: a closed panel reads nothing, and reopening it reads the session's run afresh
          panelOpen && (
            <Suspense fallback={null}>
              <SessionPanel onClose={close} />
            </Suspense>
          )
        ) : bot && (DetailsPanel ? <DetailsPanel bot={bot} open={panelOpen} onClose={close} /> : <DetailsFallback bot={bot} onClose={close} />)}
      </aside>
      <CommandPalette />
    </div>
    <SetupWizard />
    </MentionContext.Provider>
  );
}
