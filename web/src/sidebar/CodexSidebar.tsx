import { useMemo, useState, type KeyboardEvent } from "react";
import { selectAsks, selectSidebarBots, useStore } from "../state/store";
import type { ThreadRow } from "../threads/types";
import { rowStatus } from "../threads/ThreadTree";
import { Avatar, CalendarIcon, GearIcon, GridIcon, PlugIcon, PlusIcon, SearchIcon, TerminalIcon } from "../ui";
import { t } from "../i18n";
import { matchesSearch, searchKey } from "../lib/textMatch";
import { NeedsStrip } from "./Needs";
import { SidebarResizer } from "./SidebarResizer";
import { UpdateButton } from "./UpdateButton";
import { openNewSessionMenu } from "../sessions/SessionsSection";
import { Usage } from "./Usage";
import "./codexSidebar.css";
import { DevinSidebarRow } from "../devin/DevinSidebarRow";
import { TeamSidebarSection } from "../team/TeamSidebarSection";

const collapseKey = (bot: string, cwd: string) => `capri.codex.collapsed.${bot}.${encodeURIComponent(cwd)}`;
const basename = (path: string) => path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
const recency = (row: ThreadRow) => row.last ?? row.started_at ?? 0;
const newestFirst = (a: ThreadRow, b: ThreadRow) => recency(b) - recency(a);

function readCollapsed(key: string) {
  try {
    return localStorage.getItem(key) === "true";
  } catch {
    return false;
  }
}

function writeCollapsed(key: string, collapsed: boolean) {
  try {
    localStorage.setItem(key, String(collapsed));
  } catch {
    /* no storage */
  }
}

function moveTreeFocus(event: KeyboardEvent<HTMLElement>) {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const current = (event.target as HTMLElement).closest('[role="treeitem"]');
  if (!current) return;
  const items = [...event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="treeitem"]')];
  const index = items.indexOf(current as HTMLButtonElement);
  if (index < 0) return;
  event.preventDefault();
  items[Math.max(0, Math.min(items.length - 1, index + (event.key === "ArrowDown" ? 1 : -1)))]?.focus();
}

export function filterCodexThreads(all: ThreadRow[], query: string) {
  const needle = searchKey(query.trim());
  if (!needle) return all;
  const matched = new Set(all.filter((row) => matchesSearch(needle, row.title)).map((row) => row.thread));
  const byId = new Map(all.map((row) => [row.thread, row]));
  for (const id of [...matched]) {
    let row = byId.get(id);
    while (row?.parent_thread_id && byId.has(row.parent_thread_id)) {
      matched.add(row.parent_thread_id);
      row = byId.get(row.parent_thread_id);
    }
  }
  return all.filter((row) => matched.has(row.thread));
}

export function groupCodexThreads(rows: ThreadRow[]) {
  const grouped = new Map<string, ThreadRow[]>();
  for (const row of rows) {
    const cwd = row.compare_group && row.worktree?.repo ? row.worktree.repo : row.cwd?.trim() ?? "";
    grouped.set(cwd, [...(grouped.get(cwd) ?? []), row]);
  }
  return [...grouped.entries()].sort(([a, rowsA], [b, rowsB]) => {
    if (!a) return 1;
    if (!b) return -1;
    const recent = recency(rowsB[0]!) - recency(rowsA[0]!);
    return recent || basename(a).localeCompare(basename(b));
  });
}

export function CodexSidebar({ rail = false }: { rail?: boolean }) {
  const s = useStore();
  const bots = selectSidebarBots(s);
  const bot = bots.find((b) => b.name === s.selectedBot) ?? s.bots.find((b) => b.name === s.selectedBot);
  const [query, setQuery] = useState("");
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const rows = useMemo(() => {
    const all = (bot ? s.threads[bot.name] ?? [] : []).slice().sort(newestFirst);
    return filterCodexThreads(all, query);
  }, [bot?.name, s.threads, query]);
  const groups = useMemo(() => groupCodexThreads(rows), [rows]);
  const asks = selectAsks(s);
  const toggleGroup = (key: string) => {
    const storageKey = collapseKey(bot?.name ?? "", key);
    const next = !(collapsed[storageKey] ?? readCollapsed(storageKey));
    writeCollapsed(storageKey, next);
    setCollapsed((current) => ({ ...current, [storageKey]: next }));
  };
  const threadTree = (groupRows: ThreadRow[]) => {
    if (!bot) return null;
    const ids = new Set(groupRows.map((row) => row.thread));
    const compareGroups = new Map<string, ThreadRow[]>();
    for (const row of groupRows) {
      if (!row.compare_group) continue;
      compareGroups.set(row.compare_group, [...(compareGroups.get(row.compare_group) ?? []), row]);
    }
    const displayed = groupRows.filter((row) => {
      if (!row.compare_group) return true;
      return compareGroups.get(row.compare_group)?.[0]?.thread === row.thread;
    });
    const children = new Map<string, ThreadRow[]>();
    for (const row of groupRows) {
      if (!row.parent_thread_id || !ids.has(row.parent_thread_id)) continue;
      const nested = children.get(row.parent_thread_id) ?? [];
      nested.push(row);
      children.set(row.parent_thread_id, nested);
    }
    const renderRow = (row: ThreadRow, level: number) => {
      const members = row.compare_group ? compareGroups.get(row.compare_group) ?? [row] : [row];
      const statuses = members.map((member) => rowStatus(s, bot.name, member));
      const status = statuses.includes("needs_you")
        ? "needs_you"
        : statuses.includes("running")
          ? "running"
          : statuses.includes("failed")
            ? "failed"
            : statuses[0];
      const dot = status === "running" ? "running" : status === "needs_you" ? "needs-you" : status === "failed" ? "error" : null;
      return (
        <li key={row.thread} role="none">
          <button
            type="button"
            className={`codex-thread${s.ui.thread === row.thread ? " on" : ""}`}
            role="treeitem"
            aria-level={level + 1}
            aria-current={s.ui.thread === row.thread ? "page" : undefined}
            title={row.title}
            data-testid={`codex-thread-${row.thread}`}
            onClick={() => void s.openThread(bot.name, row.thread)}
          >
            {dot && <span className={`codex-status-dot ${dot}`} data-testid="codex-status-dot" data-state={dot} aria-hidden="true" />}
            <span className="codex-thread-title">{row.title || t("thread.untitled")}</span>
            {row.compare_group && <span className="codex-compare-badge">{t("compare.models", { count: compareGroups.get(row.compare_group)?.length ?? 2 })}</span>}
          </button>
          {(children.get(row.thread) ?? []).length > 0 && (
            <ul className="codex-thread-children" role="group">
              {(children.get(row.thread) ?? []).map((child) => renderRow(child, level + 1))}
            </ul>
          )}
        </li>
      );
    };
    return (
      <ul
        className="codex-thread-list"
        role="tree"
        aria-label={t("codex.chats")}
      >
        {displayed.filter((row) => !row.parent_thread_id || !ids.has(row.parent_thread_id)).map((row) => renderRow(row, 0))}
      </ul>
    );
  };

  return (
    <aside className={`side codex-sidebar${rail ? " rail-sidebar" : ""}`} data-testid="codex-sidebar" onKeyDown={moveTreeFocus}>
      <div className="codex-side-head">
        {rail ? <div className="codex-rail-bot"><Avatar bot={bot?.name ?? ""} size={24} /><b>{bot?.display_name || bot?.name}</b></div> :
          <div className="cap-brand">
            <span className="cap-dots" aria-hidden="true"><i /><i /><i /></span>
            <span className="cap-mark" aria-hidden="true">C</span>
            <span>{t("app.brand")}</span>
          </div>}
      </div>
      <DevinSidebarRow />
      <TeamSidebarSection />
      {rail ? <div className="codex-actions">
        <button type="button" className={`codex-action${s.ui.view === "chat" && !s.ui.thread ? " on" : ""}`} onClick={() => bot && void s.selectBot(bot.name)}>
          <Avatar bot={bot?.name ?? ""} size={17} /><span>{t("codex.mainChat")}</span>
        </button>
      </div> : <div className="codex-actions">
        <button type="button" className="codex-action" onClick={() => bot && void s.newThread(bot.name)}>
          <PlusIcon /><span>{t("codex.newThread")}</span>
        </button>
        <label className="codex-search">
          <SearchIcon />
          <input
            type="search"
            placeholder={t("codex.search")}
            aria-label={t("codex.search")}
            data-testid="codex-search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => event.key === "Escape" && setQuery("")}
          />
        </label>
        <button type="button" className={`codex-action${s.ui.view === "plugins" ? " on" : ""}`} onClick={() => s.openPlugins()}>
          <PlugIcon /><span>{t("nav.plugins")}</span>
        </button>
        <button type="button" className={`codex-action${s.ui.view === "automations" ? " on" : ""}`} onClick={() => s.openAutomations()}>
          <CalendarIcon /><span>{t("nav.automations")}</span>
        </button>
        <button type="button" className={`codex-action${s.ui.view === "apps" ? " on" : ""}`} onClick={() => s.openApps()}>
          <GridIcon /><span>{t("nav.apps")}</span>
        </button>
        {s.ui.look.missionControl && <button type="button" className={`codex-action${s.ui.view === "mission" ? " on" : ""}`} onClick={() => s.openMission()}>
          <GridIcon /><span>{t("nav.mission")}</span>
        </button>}
      </div>}
      <NeedsStrip asks={asks} />
      <div className="codex-projects">
        <div className="codex-section-label">{t("codex.projects")}</div>
        {groups.filter(([cwd]) => !!cwd).map(([cwd, projectRows]) => {
          const key = collapseKey(bot?.name ?? "", cwd);
          const closed = collapsed[key] ?? readCollapsed(key);
          return (
            <section className="codex-project" key={cwd} data-testid="codex-project">
              <div className="codex-project-head">
                <button type="button" aria-expanded={!closed} title={cwd} onClick={() => toggleGroup(cwd)}>
                  <span className={`codex-caret${closed ? "" : " open"}`} aria-hidden="true" />
                  <span>{basename(cwd)}</span>
                </button>
                <button
                  type="button"
                  className="codex-project-add"
                  title={t("codex.newInProject", { project: basename(cwd) })}
                  aria-label={t("codex.newInProject", { project: basename(cwd) })}
                  onClick={() => bot && void s.newThread(bot.name, cwd)}
                >
                  <PlusIcon />
                </button>
              </div>
              {!closed && threadTree(projectRows)}
            </section>
          );
        })}
      </div>
      <section className="codex-chats">
        <div className="codex-section-label">{t("codex.chats")}</div>
        {threadTree(groups.find(([cwd]) => !cwd)?.[1] ?? [])}
      </section>
      {rail && <div className="codex-rail-actions">
        <button type="button" className="codex-action" onClick={() => bot && void s.newThread(bot.name)}><PlusIcon /><span>{t("codex.newThread")}</span></button>
        <button type="button" className="codex-action" onClick={() => openNewSessionMenu()}><TerminalIcon /><span>{t("nav.terminals")}</span></button>
        <div className="codex-rail-links">
          <button type="button" title={t("nav.plugins")} aria-label={t("nav.plugins")} className={s.ui.view === "plugins" ? "on" : ""} onClick={() => s.openPlugins()}><PlugIcon /></button>
          <button type="button" title={t("nav.automations")} aria-label={t("nav.automations")} className={s.ui.view === "automations" ? "on" : ""} onClick={() => s.openAutomations()}><CalendarIcon /></button>
          <button type="button" title={t("nav.apps")} aria-label={t("nav.apps")} className={s.ui.view === "apps" ? "on" : ""} onClick={() => s.openApps()}><GridIcon /></button>
        </div>
      </div>}
      {rail && <footer className="codex-side-foot rail-side-foot">
        <Usage />
        <div className="codex-foot-actions"><UpdateButton /></div>
      </footer>}
      {!rail && <footer className="codex-side-foot">
        <label className="codex-bot-select">
          <span className="codex-bot-mark" aria-hidden="true">{(bot?.display_name ?? "C").slice(0, 1)}</span>
          <select aria-label={t("codex.bot")} value={bot?.name ?? ""} onChange={(event) => void s.selectBot(event.target.value)}>
            {bots.map((entry) => <option key={entry.name} value={entry.name}>{entry.display_name || entry.name}</option>)}
          </select>
        </label>
        <Usage />
        <div className="codex-foot-actions">
          <UpdateButton />
          <button type="button" title={t("nav.settings")} aria-label={t("nav.settings")} onClick={() => s.openSettings()}><GearIcon /></button>
        </div>
      </footer>}
        <SidebarResizer rail={rail} />
    </aside>
  );
}
