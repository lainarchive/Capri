import { useCallback, useEffect, useRef, useState } from "react";
import "./sidebar.css";
import { selectAsks, selectSidebarBots, useStore } from "../state/store";
import { openNewSessionMenu, SessionList, SessionsHeader } from "../sessions/SessionsSection";
import { CalendarIcon, GearIcon, GridIcon, IconButton, PlugIcon, PlusIcon, SearchIcon } from "../ui";
import { BotRow, threadsLatest } from "./BotRow";
import { threadKey } from "../threads/types";
import { useRowDrag } from "./useRowDrag";
import { Usage } from "./Usage";
import "../sessions/sessions.css";
import { SessionBackgroundMenu } from "../sessions/SessionBackgroundMenu";
import { SESSIONS_ENTRY } from "../sessions/entry";
import { NeedsStrip } from "./Needs";
import { UpdateButton } from "./UpdateButton";
import { t } from "../i18n";
import { hiddenThreadUnread, ThreadTree } from "../threads/ThreadTree";
import { Dock } from "./Dock";
import { useBotsAbove } from "./dockState";
import { revealBotTop, revealPending, wholeTopOf } from "./revealBot";
import { useEdgeFade } from "./edgeFade";
import { SplitDivider, useSideSplit } from "./SideSplit";
import { SidebarResizer } from "./SidebarResizer";
import { useAutoSplit } from "./autoSplit";
import { DiskChip } from "./DiskChip";
import { CpuChip } from "./CpuChip";
import { matchesSearch, searchKey } from "../lib/textMatch";
import type { PluginManagerEntry } from "../lib/protocol";
import { transparentPanelSrcdoc } from "./panelSrcdoc";
import { DevinSidebarRow } from "../devin/DevinSidebarRow";
import { TeamSidebarSection } from "../team/TeamSidebarSection";

const sessionBackground = (target: EventTarget) => target instanceof Element && !target.closest(".ss-row, .tg-h, button, input, textarea, select, a, [contenteditable], [role=menu], [role=menuitem]");

/** The open bot or thread row scrolls into view inside BOTS (never moving TERMINALS). */
function useRevealBot(bot: string | null, thread: string | null, inChat: boolean) {
  useEffect(() => {
    if (!inChat || !bot) return;
    // a bot clicked in the sidebar or the dock rises to the top on its own (revealBot): no nearest-scroll under it
    if (!thread && revealPending(bot)) return;
    const sel = thread ? `[data-testid="thread-row-${CSS.escape(thread)}"]` : `[data-testid="bot-${CSS.escape(bot)}"]`;
    document.querySelector(sel)?.scrollIntoView({ block: "nearest" });
    // then the top edge on a whole row, once the list has its final size (a jump from the Needs strip closes the
    // strip's list above it): a jump to an ask lands the row at the bottom edge, which cut the row at the top
    let raf = requestAnimationFrame(() => {
      raf = requestAnimationFrame(() => {
        const row = document.querySelector<HTMLElement>(sel);
        const list = row?.closest<HTMLElement>(".bot-list");
        if (!row || !list) return;
        row.scrollIntoView({ block: "nearest" });
        list.scrollTop = wholeTopOf(list, row, list.scrollTop);
      });
    });
    return () => cancelAnimationFrame(raf);
  }, [bot, thread, inChat]);
}

export function Sidebar() {
  const s = useStore();
  const [q, setQ] = useState("");
  const [sessionMenu, setSessionMenu] = useState<{ x: number; y: number; focus: HTMLElement } | null>(null);
  const closeSessionMenu = useCallback(() => setSessionMenu(null), []);
  // the bots whose threads all show ("Show N more" pressed): the rest of a bot's threads are out of view, so their
  // unread answers count on its row
  const [allThreads, setAllThreads] = useState<readonly string[]>([]);
  const [panelPlugins, setPanelPlugins] = useState<PluginManagerEntry[]>([]);
  const [panelContent, setPanelContent] = useState<{ title: string; html: string } | null>(null);
  const needle = searchKey(q.trim());
  const listed = selectSidebarBots(s);
  const bots = needle
    ? listed.filter((b) => matchesSearch(needle, b.display_name, b.name))
    : listed;
  const asks = selectAsks(s);
  // hold a row to drag it; off while searching, where a row's place in the filtered list is not its sidebar place
  const drag = useRowDrag(
    listed.map((b) => b.name),
    s.ui.pinned,
    !needle,
    (bot, to) => s.moveBot(bot, to),
  );
  const inSettings = s.ui.view === "settings";
  const inChat = s.ui.view === "chat";
  useRevealBot(s.selectedBot, s.ui.thread, inChat);
  const botList = useRef<HTMLElement>(null);
  const botNav = useEdgeFade<HTMLElement>(botList);
  // the dock: the bots scrolled out of view at the top of BOTS (none at the top: no dock)
  const above = useBotsAbove(botList);
  // BOTS | TERMINALS: auto (each takes what its rows need and they share the rest) or the share the person dragged
  const botSec = useRef<HTMLElement>(null);
  const termSec = useRef<HTMLElement>(null);
  const split = useSideSplit(botSec, termSec);
  // auto (nothing dragged, no search): each region as tall as its rows, or cut on a whole row (autoSplit.ts)
  useAutoSplit(botSec, termSec, SESSIONS_ENTRY && !needle && split.share === null);
  const refreshPanels = useCallback(() => {
    void s.pluginManagerList().then(setPanelPlugins).catch(() => setPanelPlugins([]));
  }, [s.pluginManagerList]);
  useEffect(() => {
    if (s.conn === "open") refreshPanels();
  }, [s.conn, s.ui.view, refreshPanels]);
  useEffect(() => {
    window.addEventListener("capri-plugins-change", refreshPanels);
    return () => window.removeEventListener("capri-plugins-change", refreshPanels);
  }, [refreshPanels]);

  return (
    <aside className="side" data-testid="sidebar">
      <div className="side-top">
        <div className="cap-brand">
          <span className="cap-dots" aria-hidden="true"><i /><i /><i /></span>
          <span className="cap-mark" aria-hidden="true">C</span>
          <span>{t("app.brand")}</span>
        </div>
        <div className="side-add">
          <IconButton label={t("sessions.new")} onClick={() => openNewSessionMenu()}>
            <PlusIcon />
          </IconButton>
        </div>
      </div>
      <DevinSidebarRow />
      <TeamSidebarSection />
      <label className="search">
        <SearchIcon />
        <input
          type="search"
          placeholder={t("nav.search")}
          aria-label={t("nav.search")}
          data-testid="bot-search"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && setQ("")}
        />
      </label>
      <NeedsStrip asks={asks} />
      {panelPlugins.some((plugin) => plugin.enabled && plugin.panels.length > 0) && (
        <section className="side-sec plugin-panels" data-testid="sidebar-panels">
          <div className="side-sh">{t("side.panels")}</div>
          {panelPlugins.filter((plugin) => plugin.enabled).flatMap((plugin) => plugin.panels.map((panel) => (
            <button
              className="plugin-panel-link"
              key={`${plugin.id}:${panel.id}`}
              type="button"
              onClick={() => {
                void s.pluginManagerPanel(plugin.id, panel.id)
                  .then((html) => setPanelContent({ title: panel.title, html }))
                  .catch(() => setPanelContent(null));
              }}
            >
              {panel.title}
            </button>
          )))}
          {panelContent && (
            <div className="plugin-panel-content">
              <div className="side-sh">{panelContent.title}</div>
              <iframe title={panelContent.title} srcDoc={transparentPanelSrcdoc(panelContent.html)} sandbox="allow-scripts" />
            </div>
          )}
        </section>
      )}
      <section ref={botSec} className={`side-sec${needle && bots.length === 0 ? " side-sec-fit" : ""}`} data-testid="side-bots" style={needle ? undefined : split.bots}>
        <div className="side-sh">{t("nav.bots")}</div>
        <nav ref={botNav} className="bot-list" aria-label={t("nav.bots")} role="tree">
          {bots.map((b) => {
            const pinned = s.ui.pinned.includes(b.name);
            const hasThreads = (s.threads[b.name]?.length ?? 0) > 0;
            // a new thread on a bot that is up; a bot on another computer gets it too (its thread is a session on its
            // own gateway, made by that computer's bridge); an offline bot gets none, as in the menu
            const onNew = b.status === "offline" ? undefined : () => void s.newThread(b.name);
            const groupId = `threads-of-${b.name.replace(/[^A-Za-z0-9_-]/g, "_")}`;
            const allShown = allThreads.includes(b.name);
            return (
            <BotRow
              key={b.name}
              bot={b}
              chat={s.chats[b.name]}
              unread={(s.unread[b.name] ?? 0) + hiddenThreadUnread(s, b.name, allShown)}
              active={inChat && s.selectedBot === b.name && !s.ui.thread}
              asks={asks.filter((a) => a.bot === b.name)}
              pinned={pinned}
              onSelect={() => {
                revealBotTop(b.name);
                void s.selectBot(b.name);
              }}
              drag={drag.row(b.name)}
              groupId={hasThreads ? groupId : undefined}
              latest={hasThreads ? threadsLatest(s.threads[b.name]!, (th) => s.chats[threadKey(b.name, th)]) : null}
              menu={{
                onNewThread: onNew,
                pinned,
                onPin: () => s.pinBot(b.name, !pinned),
                offline: b.status === "offline",
                onRemove: listed.length > 1 ? () => s.listBot(b.name, false) : undefined,
              }}
            >
              {/* its threads; a new one opens from the row's + (hover), its menu, or ./thread */}
              {hasThreads && (
                <ThreadTree
                  bot={b.name}
                  id={groupId}
                  all={allShown}
                  onAll={(on) => setAllThreads((was) => (on ? [...was, b.name] : was.filter((n) => n !== b.name)))}
                />
              )}
            </BotRow>
            );
          })}
          {needle && bots.length === 0 && <div className="bot-empty">{t("side.noBot", { q: q.trim() })}</div>}
        </nav>
      </section>
      {SESSIONS_ENTRY && <SplitDivider share={split.share} onDrag={split.onDrag} onReset={split.reset} onKey={split.onKey} />}
      {SESSIONS_ENTRY && (
      <section
        ref={termSec}
        className="side-sec"
        data-testid="side-sessions"
        style={needle ? undefined : split.terms}
        tabIndex={-1}
        onPointerDown={(e) => {
          // Keep the previous focus available for Escape, before the right press can blur it.
          if (e.button === 2 && sessionBackground(e.target)) e.preventDefault();
        }}
        onContextMenu={(e) => {
          // Rows own their menu; controls and text fields keep their native context menu.
          if (!sessionBackground(e.target)) return;
          e.preventDefault();
          const focus = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : e.currentTarget;
          const box = e.currentTarget.getBoundingClientRect();
          setSessionMenu({ x: e.clientX || box.left + 8, y: e.clientY || box.top + 8, focus });
        }}
      >
        <SessionsHeader />
        <SessionList needle={needle} query={q.trim()} />
        {sessionMenu && <SessionBackgroundMenu at={sessionMenu} onClose={closeSessionMenu} />}
      </section>
      )}
      <Dock above={needle ? [] : above} />
      <div className="side-foot">
        {/* little disk space left on the home folder's volume (src/lib/disk.ts); nothing while it is fine */}
        <DiskChip />
        {/* another app keeping a CPU core busy (src/lib/cpu.ts); nothing while none does */}
        <CpuChip />
        {/* one compact row with Apps, Automations, Plugins, Settings and usage */}
        <div className="foot-row" data-testid="foot-row">
          {s.ui.look.missionControl && <button type="button" className={`nav nav-i${s.ui.view === "mission" ? " on" : ""}`} title={t("nav.mission")} aria-label={t("nav.mission")} onClick={() => s.openMission()}><GridIcon /></button>}
          <button
            type="button"
            className={`nav nav-i${s.ui.view === "apps" ? " on" : ""}`}
            title={t("nav.apps")}
            onClick={() => (s.ui.view === "apps" ? s.closeSettings() : s.openApps())}
            data-testid="nav-apps"
          >
            <GridIcon />
            <span className="vh">{t("nav.apps")}</span>
          </button>
          <button
            type="button"
            className={`nav nav-i${s.ui.view === "automations" ? " on" : ""}`}
            title={t("nav.automations")}
            onClick={() => (s.ui.view === "automations" ? s.closeSettings() : s.openAutomations())}
            data-testid="nav-automations"
          >
            <CalendarIcon />
            <span className="vh">{t("nav.automations")}</span>
          </button>
          <button
            type="button"
            className={`nav nav-i${s.ui.view === "plugins" ? " on" : ""}`}
            title={t("nav.plugins")}
            onClick={() => (s.ui.view === "plugins" ? s.closeSettings() : s.openPlugins())}
            data-testid="nav-plugins"
          >
            <PlugIcon />
            <span className="vh">{t("nav.plugins")}</span>
          </button>
          <button
            type="button"
            className={`nav nav-i${inSettings && s.ui.settingsPage !== "accounts" ? " on" : ""}`}
            title={t("nav.settings")}
            onClick={() => (inSettings ? s.closeSettings() : s.openSettings())}
            data-testid="nav-settings"
          >
            <GearIcon />
            <span className="vh">{t("nav.settings")}</span>
          </button>
          <Usage />
        </div>
        <div className="me" data-testid="me">
          <UpdateButton />
        </div>
      </div>
      <SidebarResizer />
    </aside>
  );
}
