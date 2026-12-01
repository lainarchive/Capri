import { useEffect, useMemo, useState } from "react";
import { useStore, selectSidebarBots } from "../state/store";
import { threadKey } from "../threads/types";
import { parseCommands } from "../chat/parts/commands";
import { openNewChatMenu } from "../sessions/SessionsSection";
import { toggleTerminal } from "../terminal/state";
import { t } from "../i18n";
import { isMacPlatform } from "../lib/power";
import "./palette.css";

export interface PaletteItem {
  id: string;
  group: string;
  label: string;
  search: string;
  run: () => void;
  hint?: string;
}

type Layout = "omher" | "codex" | "rail";

export function layoutActionLabel(layout: Layout): string {
  const names = { omher: t("look.omher"), codex: t("look.codex"), rail: t("look.rail") };
  return t("palette.switchToLayout", { layout: names[layout] });
}

export function fuzzyRank(text: string, query: string): number | null {
  const haystack = text.toLocaleLowerCase();
  const needle = query.toLocaleLowerCase().trim();
  if (!needle) return 0;
  let at = 0;
  let score = 0;
  let previous = -2;
  for (const char of needle) {
    const found = haystack.indexOf(char, at);
    if (found < 0) return null;
    score += found === previous + 1 ? 2 : Math.max(0, 8 - found);
    previous = found;
    at = found + 1;
  }
  return score;
}

export function rankPalette(items: PaletteItem[], query: string, recent: string[] = []): PaletteItem[] {
  const recency = new Map(recent.map((id, index) => [id, index]));
  const needle = query.toLocaleLowerCase().trim();
  const rank = (item: PaletteItem): { tier: number; quality: number } | null => {
    if (!needle) return { tier: 0, quality: 0 };
    const candidates = [item.label, item.search].map((text) => text.toLocaleLowerCase().trim()).filter(Boolean);
    if (candidates.some((text) => text === needle)) return { tier: 0, quality: 0 };
    if (candidates.some((text) => text.startsWith(needle))) return { tier: 1, quality: 0 };
    if (candidates.some((text) => text.split(/[\s/._-]+/).some((word) => word.startsWith(needle)))) return { tier: 2, quality: 0 };
    if (candidates.some((text) => text.includes(needle))) return { tier: 3, quality: 0 };
    const scores = candidates.map((text) => fuzzyRank(text, needle)).filter((score): score is number => score !== null);
    return scores.length ? { tier: 4, quality: Math.max(...scores) } : null;
  };
  return items.map((item, index) => ({ item, index, rank: rank(item) }))
    .filter((entry): entry is { item: PaletteItem; index: number; rank: { tier: number; quality: number } } => entry.rank !== null)
    .sort((a, b) => a.rank.tier - b.rank.tier || b.rank.quality - a.rank.quality ||
      (recency.get(a.item.id) ?? Infinity) - (recency.get(b.item.id) ?? Infinity) || a.index - b.index)
    .slice(0, 50).map(({ item }) => item);
}

export function activatePaletteItem(item: PaletteItem) { item.run(); }

function PaletteIcon({ group }: { group: string }) {
  return <svg className="palette-icon" viewBox="0 0 16 16" aria-hidden="true">
    {group === t("palette.threads") ? <><path d="M3 2.5h7l3 3v8H3z" /><path d="M10 2.5v3h3M5.5 8h5M5.5 10.5h5" /></> :
      group === t("palette.commands") ? <><path d="m3 4 4 4-4 4M9 12h4" /></> :
        group === t("palette.bots") ? <><circle cx="8" cy="5" r="2.5" /><path d="M3 13c.5-2.3 2.2-3.5 5-3.5s4.5 1.2 5 3.5z" /></> :
          group === t("palette.pages") ? <><path d="M3 2.5h7l3 3v8H3z" /><path d="M10 2.5v3h3M5.5 8h5M5.5 10.5h5" /></> :
            <><path d="m4 8 3 3 5-6" /><circle cx="8" cy="8" r="6" /></>}
  </svg>;
}

function paletteHint(item: PaletteItem): string {
  const mac = isMacPlatform();
  if (item.hint) return item.hint;
  if (item.id === "mission") return mac ? "⌘⇧M" : "Ctrl+Shift+M";
  if (item.id === "terminal") return "Ctrl+`";
  if (item.id.startsWith("slash:")) return "Enter";
  return "↵";
}

export function CommandPalette() {
  const s = useStore();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [recent, setRecent] = useState<string[]>(() => {
    if (typeof localStorage === "undefined") return [];
    try { return JSON.parse(localStorage.getItem("capri.palette.recent") || "[]") as string[]; } catch { return []; }
  });
  const [commands, setCommands] = useState<{ bot: string; rows: ReturnType<typeof parseCommands> } | null>(null);
  const bot = s.bots.find((candidate) => candidate.name === s.selectedBot);
  useEffect(() => {
    if (!s.ui.paletteOpen || !bot) return;
    let alive = true;
    void s.slashCommands(bot.name).then((raw) => alive && setCommands({ bot: bot.name, rows: parseCommands(raw) }));
    return () => { alive = false; };
  }, [s.ui.paletteOpen, bot?.name, s.slashCommands]);
  const items = useMemo<PaletteItem[]>(() => {
    if (!s.ui.paletteOpen || !s.ui.look.commandPalette) return [];
    const result: PaletteItem[] = [];
    for (const owner of s.bots) {
      for (const row of s.threads[owner.name] ?? []) result.push({ id: `thread:${owner.name}:${row.thread}`, group: t("palette.threads"), label: row.title, search: owner.display_name || owner.name, hint: owner.display_name || owner.name, run: () => void s.openThread(owner.name, row.thread) });
    }
    for (const owner of selectSidebarBots(s)) result.push({ id: `bot:${owner.name}`, group: t("palette.bots"), label: owner.display_name || owner.name, search: owner.name, hint: owner.name, run: () => void s.selectBot(owner.name) });
    const page = (id: string, label: string, run: () => void): PaletteItem => ({ id, group: t("palette.pages"), label, search: label, run });
    result.push(page("settings", t("nav.settings"), () => s.openSettings()));
    result.push(page("settings:general", t("set.general"), () => s.openSettings("general")));
    result.push(page("settings:appearance", t("set.appearance"), () => s.openSettings("general")));
    result.push(page("settings:providers", t("set.providers"), () => s.openSettings("providers")));
    result.push(page("settings:terminal", t("set.terminal"), () => s.openSettings("terminal")));
    result.push(page("settings:agents", t("set.agents"), () => s.openSettings("agents")));
    result.push(page("settings:voice", t("set.voice"), () => s.openSettings("voice")));
    result.push(page("settings:mcp", t("set.mcp"), () => s.openSettings("mcp")));
    result.push(page("plugins", t("nav.plugins"), () => s.openPlugins()));
    result.push(page("automations", t("nav.automations"), () => s.openAutomations()));
    result.push(page("apps", t("nav.apps"), () => s.openApps()));
    if (s.ui.look.missionControl) result.push(page("mission", t("mission.title"), () => s.openMission()));
    result.push({ id: "new-thread", group: t("palette.actions"), label: t("palette.newThread"), search: "new chat", run: () => openNewChatMenu() });
    for (const layout of ["omher", "codex", "rail"] as const) result.push({ id: `layout:${layout}`, group: t("palette.actions"), label: layoutActionLabel(layout), search: layout, run: () => s.setLook({ layout }) });
    result.push({ id: "details", group: t("palette.actions"), label: t("palette.details"), search: "panel", run: () => s.togglePanel() });
    result.push({ id: "terminal", group: t("palette.actions"), label: t("palette.terminal"), search: "shell", run: toggleTerminal });
    if (s.ui.look.reviewMode && s.ui.thread && s.selectedBot) result.push({ id: "review", group: t("palette.actions"), label: t("palette.review"), search: "git changes", run: () => s.setReviewMode(s.selectedBot!, s.ui.thread!, !s.ui.reviewMode[threadKey(s.selectedBot!, s.ui.thread!)] ) });
    const list = commands?.bot === s.selectedBot ? commands.rows : [];
    for (const command of list) result.push({ id: `slash:${command.prefix}${command.name}`, group: t("palette.commands"), label: `${command.prefix}${command.name}`, search: command.description, run: () => s.prefillChat(s.ui.thread && s.selectedBot ? threadKey(s.selectedBot, s.ui.thread) : s.selectedBot ?? "", `${command.prefix}${command.name} `) });
    return result;
  }, [s, commands]);
  const shown = rankPalette(items, query, recent);
  const groups = shown.reduce<{ name: string; items: { item: PaletteItem; index: number }[] }[]>((result, item, index) => {
    const last = result.at(-1);
    if (last?.name === item.group) last.items.push({ item, index });
    else result.push({ name: item.group, items: [{ item, index }] });
    return result;
  }, []);
  useEffect(() => setActive(0), [query]);
  if (!s.ui.look.commandPalette || !s.ui.paletteOpen) return null;
  const close = () => { s.setPaletteOpen(false); setQuery(""); };
  const pick = (item?: PaletteItem) => {
    if (!item) return;
    activatePaletteItem(item);
    const next = [item.id, ...recent.filter((id) => id !== item.id)].slice(0, 12);
    setRecent(next);
    try { localStorage.setItem("capri.palette.recent", JSON.stringify(next)); } catch { /* no storage */ }
    close();
  };
  return <div className="palette-backdrop" onMouseDown={(event) => event.target === event.currentTarget && close()}>
    <section role="dialog" aria-modal="true" aria-label={t("palette.title")} className="palette-dialog">
      <div className="palette-search">
        <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="7" cy="7" r="4.5" /><path d="m10.5 10.5 3 3" /></svg>
        <input autoFocus value={query} aria-label={t("palette.title")} placeholder={t("palette.search")} onChange={(event) => setQuery(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape") { event.preventDefault(); close(); }
          if (event.key === "ArrowDown") { event.preventDefault(); setActive((index) => Math.min(shown.length - 1, index + 1)); }
          if (event.key === "ArrowUp") { event.preventDefault(); setActive((index) => Math.max(0, index - 1)); }
          if (event.key === "Enter") { event.preventDefault(); pick(shown[active]); }
        }} />
        <kbd>{t("palette.escape")}</kbd>
      </div>
      <div role="listbox" aria-label={t("palette.results")} aria-activedescendant={shown[active] ? `palette-${active}` : undefined}>
        {groups.map((group) => <div className="palette-group" key={group.name}>
          <h2>{group.name}</h2>
          {group.items.map(({ item, index }) => <button id={`palette-${index}`} role="option" aria-selected={index === active} key={item.id} onMouseEnter={() => setActive(index)} onClick={() => pick(item)}>
            <PaletteIcon group={item.group} /><span className="palette-label">{item.label}</span><kbd>{paletteHint(item)}</kbd>
          </button>)}
        </div>)}
      </div>
      <footer className="palette-footer"><span><kbd>↑↓</kbd> {t("palette.navigate")}</span><span><kbd>↵</kbd> {t("palette.open")}</span><span><kbd>{t("palette.escape")}</kbd> {t("palette.close")}</span></footer>
    </section>
  </div>;
}
