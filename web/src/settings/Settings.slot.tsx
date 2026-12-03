// Settings view (main column while `ui.view === "settings"`). Left list: You (Accounts), Bots (one page per bot: its
// picture and name, Persona, Memory, Automations, Elsewhere, Open threads, then Profile, Model, Work) and App (General,
// Terminal, Agents, Providers, and the other App pages). Pages are `bot:<name>` and the App page names; the page lives in the store
// (`ui.settingsPage`) so the model popover, the Details panel and the row menu's Edit bot can deep-link to a bot.
// The search field at the top of the list finds pages and settings (search.ts); while it holds a query its results
// replace the list, and picking one opens its page and scrolls to the row, which lights up for a moment.
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import "./settings.css";
import type { SlotProps } from "../features";
import type { Bot, ModelOptions } from "../lib/protocol";
import { capriApi } from "../lib/capriApi";
import { getStore, notifyEnabled, notifyErrorsEnabled, setNotifyEnabled, setNotifyErrorsEnabled, useStore } from "../state/store";
import { addToList } from "../addbot/bots";
import { appSounds, setSoundsEnabled, soundsEnabled } from "../lib/sounds";
import { LANG_NAMES, LANGS, t, type Key, type Lang } from "../i18n";
import { Avatar, GridIcon, ModelIcon, SourceIcon } from "../ui";
import { Seg } from "../chat/model/Seg";
import { reasoningPill } from "../chat/model/levels";
import { Appearance } from "./Appearance";
import { AccountsPage } from "./accounts/AccountsPage";
import { TerminalPage } from "./terminal/TerminalPage";
import { setBar, useTasks } from "../tasks/state";
import { DISK_WARN_CHOICES, diskWarn, setDiskWarn } from "../lib/disk";
import { cpuWarn, setCpuWarn } from "../lib/cpu";
import { Toggle } from "../pages/kit";
import { awakeEnabled, closeHides, isMacPlatform, setAwakeEnabled, setCloseHides } from "../lib/power";
import { AgentsPage } from "./agents/AgentsPage";
import { ProvidersPage } from "./providers/ProvidersPage";
import { McpPage } from "./providers/McpPage";
import { BrowserPage } from "./browser/BrowserPage";
import { ComputerPage } from "./computer/ComputerPage";
import { VoicePage } from "./voice/VoicePage";
import { PhonePage } from "./phone/PhonePage";
import { DevinPage } from "./devin/DevinPage";
import { TeamSettingsPage } from "../team/TeamSettingsPage";
import { AvatarEditor, BotFacts, NameEditor, PictureActions, placeName, useBotInfo, usePictureEditor } from "./BotIdentity";
import { BotSections } from "./BotSections";
import { BackupModel } from "./BackupModel";
import { matchesSearch, searchKey } from "../lib/textMatch";
import { useShells } from "../sessions/newMenu";
import { SHORTCUTS } from "./shortcuts";
import { updates, useUpdates } from "../sidebar/updateApp";
import { updateHost } from "../sidebar/updater";
import { busy } from "../sidebar/updateFlow";
import { searchSettings, settingsEntries, type SearchEntry } from "./search";
import { closeReport, openReport, ReportDialog, useReportOpen } from "./ReportDialog";
import { onTrace, setTrace, traceLines, traceState } from "../sessions/inputTrace";
import { reopenSetupWizard } from "../setup/setup";

export const slot = "settings";

const APP_PAGES: { id: string; label: Key }[] = [
  { id: "general", label: "set.general" },
  { id: "terminal", label: "set.terminal" },
  { id: "agents", label: "set.agents" },
  { id: "providers", label: "set.providers" },
  { id: "sandbox", label: "set.sandbox" },
  { id: "voice", label: "set.voice" },
  { id: "mcp", label: "set.mcp" },
  { id: "browser", label: "set.browser" },
  { id: "phone", label: "set.phone" },
  { id: "devin", label: "set.devin" },
  { id: "team", label: "set.team" },
];

const STATUS: Record<string, Key> = { online: "bot.online", offline: "bot.offline", starting: "bot.starting" };
/** A bot's status in words; a status omher does not know stays as the bridge wrote it. */
export const statusText = (status: string) => (STATUS[status] ? t(STATUS[status]) : status);

export default function Settings({ page }: SlotProps["settings"]) {
  const s = useStore();
  const bot = undefined;
  const current = (
    (page === "accounts" && s.supports("accounts.list")) ||
    (page === "computer" && s.supports("computer.status")) ||
    APP_PAGES.some((p) => p.id === page)
  ) ? page : "general";
  const [q, setQ] = useState("");
  const [hit, setHit] = useState<{ page: string; row: string } | null>(null);
  const field = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  // the conditions the pages show their rows under (search.ts `when`)
  const shells = useShells();
  const entries = settingsEntries({ mac: isMacPlatform(), shells: !!shells?.length, bots: [] }).filter((entry) =>
    APP_PAGES.some((candidate) => candidate.id === entry.page) ||
    (entry.page === "accounts" && s.supports("accounts.list")),
  );
  const results = q.trim()
    ? searchSettings(entries, q)
    : null;

  // ⌘F / Ctrl+F while Settings is the surface in use (nothing focused, or focus in it); a terminal or the chat keeps
  // its own find
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.altKey || e.shiftKey) return;
      if (!(isMacPlatform() ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey)) return;
      // a non-Latin layout (Korean input on) reports the key's own letter: fall back to the physical key
      if (e.key.toLowerCase() !== "f" && !(!/^[a-z]$/i.test(e.key) && e.code === "KeyF")) return;
      const at = document.activeElement;
      if (at && at !== document.body && !at.closest(".st")) return;
      e.preventDefault();
      field.current?.focus();
      field.current?.select();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // the row lit by the last pick, and the timer that puts it out (kept past the pick, which is cleared once found)
  const lit = useRef<{ el: HTMLElement; timer: number } | null>(null);
  const unlight = () => {
    if (!lit.current) return;
    window.clearTimeout(lit.current.timer);
    lit.current.el.removeAttribute("data-search-hit");
    lit.current = null;
  };
  useEffect(() => unlight, []);

  // the picked row: found once its page has drawn it (a page may still be loading), scrolled to and lit; then the
  // pick is done, so coming back to that page later never scrolls to it again. A row that never shows is said in
  // the console (search.ts names a row its page does not draw) and the page is shown from its top.
  useEffect(() => {
    if (!hit || current !== hit.page) return;
    let tries = 0;
    let timer = 0;
    const find = () => {
      const el = findRow(body.current, hit.row);
      if (!el) {
        if (++tries < 40) {
          timer = window.setTimeout(find, 50);
          return;
        }
        console.warn(`[omher] settings search: no row "${hit.row}" on the ${hit.page} page`);
        body.current?.scrollTo?.({ top: 0 });
        setHit(null);
        return;
      }
      el.scrollIntoView({ block: "center" });
      unlight();
      el.setAttribute("data-search-hit", "");
      lit.current = { el, timer: window.setTimeout(unlight, 1600) };
      setHit(null);
    };
    find();
    return () => window.clearTimeout(timer);
  }, [hit, current]);

  const pick = (e: SearchEntry) => {
    s.openSettings(e.page);
    setHit(e.row ? { page: e.page, row: e.row } : null);
    if (!e.row) body.current?.scrollTo?.({ top: 0 });
  };
  const clear = () => {
    setQ("");
    field.current?.focus();
  };
  const step = (from: number, by: number) => {
    const opts = list.current?.querySelectorAll<HTMLButtonElement>("button");
    if (!opts?.length) return;
    opts[Math.max(0, Math.min(opts.length - 1, from + by))].focus();
  };

  return (
    <div className="st" data-testid="settings-view">
      <nav className="st-nav" aria-label={t("set.sections")}>
        <input
          ref={field}
          type="search"
          className="bots-q st-q"
          placeholder={t("set.search")}
          aria-label={t("set.search")}
          aria-controls={results ? "st-results" : undefined}
          value={q}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && q) {
              e.preventDefault();
              e.stopPropagation();
              clear();
            } else if (e.key === "ArrowDown" && results?.length) {
              e.preventDefault();
              step(-1, 1);
            } else if (e.key === "Enter" && results?.length) {
              e.preventDefault();
              pick(results[0]);
            }
          }}
          data-testid="settings-search"
        />
        {results ? (
          <div
            id="st-results"
            ref={list}
            className="st-res"
            role="listbox"
            aria-label={t("set.searchResults")}
            data-testid="settings-results"
            onKeyDown={(e) => {
              const at = [...(list.current?.querySelectorAll("button") ?? [])].indexOf(document.activeElement as HTMLButtonElement);
              if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                if (e.key === "ArrowUp" && at <= 0) field.current?.focus();
                else step(at, e.key === "ArrowDown" ? 1 : -1);
              } else if (e.key === "Escape") {
                e.preventDefault();
                e.stopPropagation();
                clear();
              }
            }}
          >
            {results.map((r) => (
              <button
                key={r.id}
                type="button"
                role="option"
                aria-selected={r.page === current && (!r.row || r.row === hit?.row)}
                onClick={() => pick(r)}
                data-testid="settings-result"
              >
                <span className="st-res-t">{r.title}</span>
                <span className="st-res-w">{r.where}</span>
              </button>
            ))}
            {results.length === 0 && (
              <div className="st-res-none" data-testid="settings-results-none">
                {t("set.searchNone", { q: q.trim() })}
              </div>
            )}
          </div>
        ) : (
          <>
            {s.supports("accounts.list") && (
              <>
                <div className="st-sh st-sh2">{t("set.you")}</div>
                <NavItem id="accounts" current={current} onPick={s.openSettings}>
                  {t("nav.accounts")}
                </NavItem>
              </>
            )}
            <div className="st-sh st-sh2">{t("set.app")}</div>
            <AppPagesNav current={current} onPick={s.openSettings} />
          </>
        )}
      </nav>
      <div className="st-body" ref={body} data-testid={`settings-page-${current.replace(":", "-")}`}>
        {bot ? (
          <BotPage bot={bot} />
        ) : current === "accounts" ? (
          <AccountsPage />
        ) : current === "bots" ? (
          <BotsPage />
        ) : current === "terminal" ? (
          <TerminalPage />
        ) : current === "agents" ? (
          <AgentsPage />
        ) : current === "providers" ? (
          <ProvidersPage />
        ) : current === "sandbox" ? (
          <SandboxPage />
        ) : current === "mcp" ? (
          <McpPage />
        ) : current === "browser" ? (
          <BrowserPage />
        ) : current === "voice" ? (
          <VoicePage />
        ) : current === "phone" ? (
          <PhonePage />
        ) : current === "devin" ? (
          <DevinPage />
        ) : current === "team" ? (
          <TeamSettingsPage />
        ) : current === "computer" && s.supports("computer.status") ? (
          <ComputerPage />
        ) : (
          <GeneralPage />
        )}
      </div>
    </div>
  );
}

/** The element that shows `title` on the open page: a setting row (its label) or a section heading. */
function findRow(root: HTMLElement | null, title: string): HTMLElement | null {
  if (!root) return null;
  const want = title.trim();
  for (const el of root.querySelectorAll<HTMLElement>(".st-row .st-k b, .st-gh, .st-gh > span, .acc-gh b")) {
    if (el.textContent?.trim() === want) return el.closest<HTMLElement>(".st-row, .st-gh, .acc-gh") ?? el;
  }
  return null;
}

function NavItem({
  id,
  current,
  onPick,
  children,
}: {
  id: string;
  current: string;
  onPick: (id: string) => void;
  children: React.ReactNode;
}) {
  const on = id === current;
  return (
    <button
      type="button"
      className={on ? "on" : undefined}
      aria-current={on ? "page" : undefined}
      onClick={() => onPick(id)}
      data-testid={`settings-nav-${id.replace(":", "-")}`}
    >
      {children}
    </button>
  );
}

export function AppPagesNav({ current, onPick }: { current: string; onPick: (id: string) => void }) {
  return (
    <>
      {APP_PAGES.map((page) => (
        <NavItem key={page.id} id={page.id} current={current} onPick={onPick}>
          {t(page.label)}
        </NavItem>
      ))}
    </>
  );
}

function Row({
  title,
  hint,
  icon,
  children,
}: {
  title: string;
  hint?: string;
  icon?: React.ReactNode;
  children?: React.ReactNode;
}) {
  return (
    <div className="st-row">
      <div className="st-k">
        <b className={icon ? "st-kt" : undefined}>
          {icon}
          {title}
        </b>
        {hint && <span>{hint}</span>}
      </div>
      {children !== undefined && <div className="st-v">{children}</div>}
    </div>
  );
}

const Value = ({ children, mono }: { children: React.ReactNode; mono?: boolean }) => (
  <span className={`st-val${mono ? " mono" : ""}`}>{children}</span>
);

function providerName(opts: ModelOptions | undefined, slug: string): string {
  return opts?.providers.find((p) => p.slug === slug)?.name ?? slug;
}

function BotPage({ bot }: { bot: Bot }) {
  const s = useStore();
  const chat = s.chats[bot.name];
  const opts = s.models[bot.name];
  const model = chat?.model || opts?.current.model || bot.model;
  const provider = chat?.provider || opts?.current.provider || bot.provider;
  const reasoning = chat?.reasoning || opts?.current.reasoning || "";
  // what the route sends for that level, from the same source as the level itself (as the model picker's pill)
  const wire = chat?.reasoning ? chat.reasoningWire : opts?.current.reasoning_wire;
  const offline = bot.status === "offline";
  const info = useBotInfo(bot);
  const picture = usePictureEditor(bot);
  const live = (bot.running || !!chat?.turn) && !offline;

  useEffect(() => {
    if (offline) return;
    if (!s.models[bot.name]) void s.loadModels(bot.name);
    // fetch once per bot page
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bot.name, offline]);

  return (
    <div className="st-page">
      <div className="be-head" data-testid="bot-head">
        <AvatarEditor bot={bot} ed={picture} />
        <div className="be-id">
          <NameEditor bot={bot} />
          <span className="be-sub">
            <i className={`st-dot ${live ? "working" : bot.status}`} aria-hidden="true" />
            <span className="be-st">{live ? t("bot.working") : statusText(bot.status)}</span>
          </span>
          {bot.description && <p className="be-desc">{bot.description}</p>}
          <div className="be-acts">
            <button type="button" className="st-btn" onClick={() => void s.selectBot(bot.name)} data-testid="bot-open-chat">
              {t("set.openChat")}
            </button>
            <PictureActions ed={picture} />
          </div>
        </div>
      </div>
      <BotFacts info={info} />
      <BotSections key={bot.name} bot={bot} />

      <div className="st-gh">{t("set.profile")}</div>
      <div className="st-grp">
        <Row title={t("set.profileId")} hint={bot.is_default ? t("set.profileDefault") : t("set.profileHere")}>
          <Value mono>{bot.name}</Value>
        </Row>
      </div>

      <div className="st-gh">{t("set.model")}</div>
      <div className="st-grp">
        <Row title={t("set.modelMain")}>
          <Value>
            {model || "—"}
            {provider && <small>{providerName(opts, provider)}</small>}
          </Value>
        </Row>
        <BackupModel key={bot.name} bot={bot} />
        <Row title={t("set.reasoning")} hint={t("set.reasoningHint")}>
          <Value>{reasoningPill(reasoning, wire, opts?.reasoning_levels) || "—"}</Value>
        </Row>
        <Row title={t("set.change")} hint={t("set.changeHint")}>
          <button type="button" className="st-btn" onClick={() => void s.selectBot(bot.name)} disabled={offline}>
            {t("set.changeInChat")}
          </button>
        </Row>
      </div>

      <div className="st-gh">{t("set.work")}</div>
      <div className="st-grp">
        <Row title={t("set.mainChat")} hint={t("set.mainChatHint")}>
          <Value>
            {chat?.loaded ? (chat.messages.length === 1 ? t("set.messages1") : t("set.messages", { n: chat.messages.length })) : "—"}
          </Value>
        </Row>
        <Row title={t("set.askBefore")} hint={t("set.askBeforeHint")}>
          <Value>{t("set.inHermes")}</Value>
        </Row>
        {s.supports("computer.bot") && <Row title={t("set.useComputer")} hint={t("set.useComputerHint")}>
          <button type="button" className="st-btn" onClick={() => s.openSettings("computer")} data-testid="bot-computer">
            {t("set.computerOpen")}
          </button>
        </Row>}
      </div>
    </div>
  );
}

/** Every bot at a glance: picture, name, status, what it is doing and where it works. It lists every profile on
 *  this computer (management, not the sidebar list); each card says whether the bot is in the sidebar, or adds it. */
function BotsPage() {
  const s = useStore();
  const [q, setQ] = useState("");
  const needle = searchKey(q.trim());
  const bots = needle ? s.bots.filter((b) => matchesSearch(needle, b.display_name, b.name, b.description, b.model)) : s.bots;
  const online = s.bots.filter((b) => b.status === "online").length;
  const working = s.bots.filter((b) => b.running || !!s.chats[b.name]?.turn).length;
  return (
    <div className="st-page st-wide">
      <div className="bots-h">
        <div>
          <b>{t("set.bots")}</b>
          <span>
            {s.bots.length === 1 ? t("set.botsCount1", { online }) : t("set.botsCount", { n: s.bots.length, online })}
            {working > 0 && t("set.botsWorking", { n: working })}
          </span>
        </div>
        <button type="button" className="st-btn bots-new" data-testid="bots-new" onClick={() => window.dispatchEvent(new Event("omher:new-bot"))}>
          {t("set.newBot")}
        </button>
        <input
          type="search"
          className="bots-q"
          placeholder={t("set.findBot")}
          aria-label={t("set.findBot")}
          value={q}
          onChange={(e) => setQ(e.target.value)}
          data-testid="bots-search"
        />
      </div>
      <div className="bots-grid" data-testid="bots-grid">
        {bots.map((b) => (
          <BotCard key={b.name} bot={b} />
        ))}
        {needle && bots.length === 0 && <div className="bots-empty">{t("set.noBotMatch", { q: q.trim() })}</div>}
      </div>
    </div>
  );
}

function BotCard({ bot }: { bot: Bot }) {
  const s = useStore();
  const info = useBotInfo(bot);
  const places = info ? Object.entries(info.places).slice(0, 3) : [];
  const live = bot.running || !!s.chats[bot.name]?.turn;
  const listed = (s.ui.roster ?? []).includes(bot.name);
  const stWord = live ? t("bot.working") : statusText(bot.status);
  return (
    <div className="bot-card-w">
    <button
      type="button"
      className="bot-card"
      onClick={() => s.openSettings(`bot:${bot.name}`)}
      data-testid={`bot-card-${bot.name}`}
    >
      <span className="bc-top">
        <Avatar bot={bot.name} size={40} />
        <span className="bc-id">
          <b>{bot.display_name}</b>
          <span>
            <i className={`st-dot ${live ? "working" : bot.status}`} aria-hidden="true" />
            <span className="bc-st" title={stWord} data-testid={`bot-status-${bot.name}`}>
              {stWord}
            </span>
            {bot.name !== bot.display_name.toLowerCase() && <code title={bot.name}>{bot.name}</code>}
          </span>
        </span>
      </span>
      {bot.description && <span className="bc-desc">{bot.description}</span>}
      <span className="bc-foot">
        <span className="bc-model">
          <ModelIcon model={bot.model} provider={bot.provider} size={11} />
          {bot.model || "—"}
        </span>
        {places.map(([src, n]) => (
          <span key={src} className="bc-place" title={t("set.placeSessions", { n, place: placeName(src) })}>
            <SourceIcon source={src} size={11} />
            {n}
          </span>
        ))}
      </span>
    </button>
      {listed ? (
        <span className="bc-list in" data-testid={`bot-inlist-${bot.name}`}>
          {t("set.inList")}
        </span>
      ) : (
        <button
          type="button"
          className="bc-list"
          onClick={() => void addToList(getStore(), bot.name, { open: false })}
          aria-label={t("ab.addOf", { name: bot.display_name })}
          data-testid={`bot-addlist-${bot.name}`}
        >
          {t("set.addToList")}
        </button>
      )}
    </div>
  );
}


function NotifySeg() {
  const [on, setOn] = useState(notifyEnabled());
  return (
    <Seg
      small
      label={t("set.notify")}
      value={on ? "on" : "off"}
      options={[
        { value: "on", label: t("set.on") },
        { value: "off", label: t("set.off") },
      ]}
      onChange={(v) => {
        setNotifyEnabled(v === "on");
        setOn(v === "on");
      }}
      testId="notify-seg"
    />
  );
}

function NotifyErrorsSeg() {
  const [on, setOn] = useState(notifyErrorsEnabled());
  return (
    <Seg
      small
      label={t("set.notifyErrors")}
      value={on ? "on" : "off"}
      options={[
        { value: "on", label: t("set.on") },
        { value: "off", label: t("set.off") },
      ]}
      onChange={(v) => {
        setNotifyErrorsEnabled(v === "on");
        setOn(v === "on");
      }}
      testId="notify-errors-seg"
    />
  );
}

function SoundsSeg() {
  const [on, setOn] = useState(soundsEnabled());
  return (
    <span className="st-pair">
      <button type="button" className="st-btn" disabled={!on} onClick={() => appSounds().preview()} data-testid="sounds-play">
        {t("sounds.play")}
      </button>
      <Seg
        small
        label={t("sounds.title")}
        value={on ? "on" : "off"}
        options={[
          { value: "on", label: t("sounds.on") },
          { value: "off", label: t("sounds.off") },
        ]}
        onChange={(v) => {
          setSoundsEnabled(v === "on");
          setOn(v === "on");
        }}
        testId="sounds-seg"
      />
    </span>
  );
}

/** Settings › General: warn below 5/10/20/50 GB of free disk space, or not at all (src/lib/disk.ts). */
function DiskWarnSeg() {
  const [v, setV] = useState(diskWarn());
  return (
    <Seg
      small
      label={t("disk.setting")}
      value={String(v)}
      options={DISK_WARN_CHOICES.map((n) => ({ value: String(n), label: n ? t("disk.gb", { n }) : t("set.off") }))}
      onChange={(x) => {
        setV(Number(x));
        setDiskWarn(Number(x));
      }}
      testId="set-disk-warn"
    />
  );
}

/** Settings › General: warn when another app keeps a CPU core busy for over a minute (src/lib/cpu.ts). On by default. */
function CpuWarnToggle() {
  const [on, setOn] = useState(cpuWarn());
  return (
    <Toggle
      on={on}
      label={t("cpu.setting")}
      onChange={(v) => {
        setOn(v);
        setCpuWarn(v);
      }}
      testId="set-cpu-warn"
    />
  );
}

function TasksBarToggle() {
  const tk = useTasks();
  return <Toggle on={tk.bar} label={t("tasks.barSetting")} onChange={setBar} testId="set-tasks-bar" />;
}

function CloseSeg() {
  const [hide, setHide] = useState(closeHides());
  return (
    <Seg
      small
      label={t("win.close")}
      value={hide ? "tray" : "quit"}
      options={[
        { value: "tray", label: t("win.closeTray") },
        { value: "quit", label: t("win.closeQuit") },
      ]}
      onChange={(v) => {
        setCloseHides(v === "tray");
        setHide(v === "tray");
      }}
      testId="window-close-seg"
    />
  );
}

function AwakeToggle() {
  const [on, setOn] = useState(awakeEnabled());
  return (
    <Toggle
      on={on}
      label={t("awake.title")}
      onChange={(v) => {
        setAwakeEnabled(v);
        setOn(v);
      }}
      testId="set-awake"
    />
  );
}

function GeneralPage() {
  const s = useStore();
  return (
    <div className="st-page">
      <div className="st-gh st-gh0">{t("set.appearance")}</div>
      <Appearance />
      <div className="st-gh">{t("set.general")}</div>
      <div className="st-grp">
        <Row title={t("set.autoResume")} hint={t("set.autoResumeHint")}>
          <AutoResumeToggle />
        </Row>
      </div>
      <div className="st-gh">{t("setup.section")}</div>
      <div className="st-grp">
        <Row title={t("setup.runAgain")} hint={t("setup.runAgainHint")}>
          <button className="st-btn" type="button" onClick={reopenSetupWizard}>{t("setup.runAgain")}</button>
        </Row>
      </div>
      <div className="st-grp st-grp-lang">
        <Row title={t("lang.title")} hint={t("lang.hint")}>
          <Seg
            small
            label={t("lang.title")}
            value={s.ui.lang}
            onChange={(v) => s.setLanguage(v as Lang)}
            options={LANGS.map((l) => ({ value: l, label: LANG_NAMES[l] }))}
            testId="language"
          />
        </Row>
      </div>
      <div className="st-gh">{t("set.notifications")}</div>
      <div className="st-grp">
        <Row title={t("set.notify")} hint={t("set.notifyHint")}>
          <NotifySeg />
        </Row>
        <Row title={t("set.notifyErrors")} hint={t("set.notifyErrorsHint")}>
          <NotifyErrorsSeg />
        </Row>
        <Row title={t("sounds.title")} hint={t("sounds.hint")}>
          <SoundsSeg />
        </Row>
        <Row title={t("disk.setting")} hint={t("disk.settingHint")}>
          <DiskWarnSeg />
        </Row>
        <Row title={t("cpu.setting")} hint={t("cpu.settingHint")}>
          <CpuWarnToggle />
        </Row>
      </div>
      <div className="st-gh">{t("set.sidebar")}</div>
      <div className="st-grp">
        <Row title={t("tasks.barSetting")} hint={t("tasks.barSettingHint")}>
          <TasksBarToggle />
        </Row>
      </div>
      <div className="st-gh">{t("set.system")}</div>
      <div className="st-grp" data-testid="set-system">
        <Row title={t("win.close")} hint={t(isMacPlatform() ? "win.closeHint" : "win.closeHintOther")}>
          <CloseSeg />
        </Row>
        <Row title={t("awake.title")} hint={t("awake.hint")}>
          <AwakeToggle />
        </Row>
      </div>
      <div className="st-gh">{t("set.keyboard")}</div>
      <div className="st-grp" data-testid="shortcuts">
        {SHORTCUTS.map(([keys, what]) => (
          <Row key={keys} title={t(what)}>
            <Value>
              <kbd className="st-kbd">{keys}</kbd>
            </Value>
          </Row>
        ))}
      </div>
      <div className="st-gh">{t("app.brand")}</div>
      <div className="st-grp">
        <UpdatesRow />
        <ReportRow />
        <TraceRow />
      </div>
    </div>
  );
}

function AutoResumeToggle() {
  const [enabled, setEnabled] = useState(true);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let active = true;
    void capriApi<{ auto_resume: boolean }>("GET", "/api/settings/general")
      .then((settings) => {
        if (active) setEnabled(settings.auto_resume);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);
  return (
    <Toggle
      on={enabled}
      label={t("set.autoResume")}
      disabled={busy}
      onChange={(next) => {
        setBusy(true);
        void capriApi<{ auto_resume: boolean }>("PUT", "/api/settings/general", { auto_resume: next })
          .then((settings) => setEnabled(settings.auto_resume))
          .finally(() => setBusy(false));
      }}
      testId="set-auto-resume"
    />
  );
}

type SandboxSettings = { enabled: boolean; runtime: string; image: string; network: boolean };

function SandboxPage() {
  const [settings, setSettings] = useState<SandboxSettings | null>(null);
  const [image, setImage] = useState("");
  const [busy, setBusy] = useState(false);
  const [testStatus, setTestStatus] = useState("");
  const [error, setError] = useState("");
  useEffect(() => {
    let active = true;
    void capriApi<SandboxSettings>("GET", "/api/sandbox")
      .then((value) => {
        if (!active) return;
        setSettings(value);
        setImage(value.image);
      })
      .catch((reason) => {
        if (active) setError(String(reason));
      });
    return () => {
      active = false;
    };
  }, []);
  const save = async (next: SandboxSettings) => {
    setBusy(true);
    setError("");
    try {
      const saved = await capriApi<SandboxSettings>("PUT", "/api/sandbox", next);
      setSettings(saved);
      setImage(saved.image);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };
  const test = async () => {
    setBusy(true);
    setTestStatus("");
    setError("");
    try {
      await capriApi("POST", "/api/sandbox/test");
      setTestStatus(t("set.sandboxTestOk"));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="st-page">
      <div className="st-gh st-gh0">{t("set.sandbox")}</div>
      <div className="st-grp">
        <Row title={t("set.sandboxEnabled")} hint={t("set.sandboxEnabledHint")}>
          <Toggle
            on={settings?.enabled ?? false}
            label={t("set.sandboxEnabled")}
            disabled={!settings || busy}
            onChange={(enabled) => settings && void save({ ...settings, enabled })}
            testId="sandbox-enabled"
          />
        </Row>
        <Row title={t("set.sandboxRuntime")}>
          <Value>{settings?.runtime || t("set.sandboxNotFound")}</Value>
        </Row>
        <Row title={t("set.sandboxImage")}>
          <span className="sb-image">
            <input
              value={image}
              onChange={(event) => setImage(event.target.value)}
              aria-label={t("set.sandboxImage")}
              disabled={!settings || busy}
              data-testid="sandbox-image"
            />
            <button
              type="button"
              className="st-btn"
              disabled={!settings || busy || !image.trim()}
              onClick={() => settings && void save({ ...settings, image })}
            >
              {t("set.save")}
            </button>
          </span>
        </Row>
        <Row title={t(settings?.network ? "set.sandboxNetworkOn" : "set.sandboxNetworkOff")} hint={t("set.sandboxNetworkHint")}>
          <Toggle
            on={settings?.network ?? false}
            label={t("set.sandboxNetwork")}
            disabled={!settings || busy}
            onChange={(network) => settings && void save({ ...settings, network })}
            testId="sandbox-network"
          />
        </Row>
        <Row title={t("set.sandboxTest")} hint={testStatus}>
          <button type="button" className="st-btn" disabled={!settings || busy} onClick={() => void test()}>
            {t("set.test")}
          </button>
        </Row>
      </div>
      {error && <div className="st-note sb-error" role="alert">{error}</div>}
    </div>
  );
}

/** Settings › General: Capri's update controller, also available in the sidebar. */
function UpdatesRow() {
  const u = useUpdates();
  const ctl = updates();
  const m = u.main;
  const n = u.note;
  const line =
    n.k === "checking"
      ? t("upd.checking")
      : n.k === "latest"
        ? t("upd.latest")
        : n.k === "checkFailed"
          ? t("upd.checkFailed", { error: n.error })
          : m.k === "found"
            ? t("upd.rowFound", { version: m.update.version })
            : m.k === "downloading"
              ? m.total
                ? t("upd.downloadingPct", { n: Math.min(100, Math.floor((m.done / m.total) * 100)) })
                : t("upd.downloading")
              : m.k === "ready"
                ? t(m.atQuit ? "upd.atQuitTip" : "upd.rowReady", { version: m.update.version })
                : m.k === "restarting"
                  ? t("upd.rowRestarting", { version: m.update.version })
                  : m.k === "waiting"
                    ? t("upd.rowWaiting", { version: m.update.version })
                    : m.k === "installed"
                      ? t("upd.rowInstalled", { version: m.update.version })
                      : m.k === "failed"
                        ? m.error
                        : "";
  // while an update is on its way (downloading, ready, restarting, installed) a check could change nothing
  const held = busy(m);
  return (
    <Row title={t("upd.row")} hint={t("upd.rowHint", { version: u.current ?? "—" })}>
      <div className="st-upd">
        {line && (
          <span className={`st-upd-note${n.k === "checkFailed" || m.k === "failed" ? " err" : ""}`} data-testid="set-update-note" aria-live="polite">
            {line}
          </span>
        )}
        <button type="button" className="st-btn" data-testid="set-update-check" disabled={n.k === "checking" || held || !updateHost()} onClick={() => void ctl.checkNow()}>
          {t("upd.checkNow")}
        </button>
      </div>
    </Row>
  );
}

/** Settings › General: Report a problem (rule 65), the dialog that shows the new issue's text before it opens. */
function ReportRow() {
  const open = useReportOpen();
  // leaving Settings › General closes the dialog: it does not come back open with the page
  useEffect(() => () => closeReport(), []);
  return (
    <Row title={t("report.row")} hint={t("report.rowHint")}>
      <button type="button" className="st-btn" data-testid="report-open" onClick={openReport}>
        {t("report.open")}
      </button>
      {open && <ReportDialog onClose={closeReport} />}
    </Row>
  );
}

const two = (n: number) => String(n).padStart(2, "0");

/** Settings › General: the input trace (rule 65), off by default, and Copy trace. */
function TraceRow() {
  const st = useSyncExternalStore(onTrace, traceState, traceState);
  const [copied, setCopied] = useState<number | null>(null);
  const until = st.until === null ? "" : `${two(new Date(st.until).getHours())}:${two(new Date(st.until).getMinutes())}`;
  const status = st.on ? t("trace.onUntil", { time: until, n: st.count }) : st.expired ? t("trace.expired", { n: st.count }) : st.count ? t("trace.kept", { n: st.count }) : "";
  const copy = () => {
    const lines = traceLines();
    void navigator.clipboard.writeText(lines.join("\n")).then(() => setCopied(lines.length), () => setCopied(null));
  };
  return (
    <Row title={t("trace.row")} hint={t("trace.rowHint")}>
      <span className="st-pair st-trace">
        {status && (
          <span className="st-upd-note" data-testid="trace-status" aria-live="polite">
            {status}
          </span>
        )}
        <button type="button" className="st-btn" data-testid="trace-copy" disabled={!st.count} onClick={copy} onBlur={() => setCopied(null)}>
          {copied === null ? t("trace.copy") : t("trace.copied", { n: copied })}
        </button>
        <Toggle on={st.on} label={t("trace.row")} onChange={(v) => setTrace(v)} testId="set-trace" />
      </span>
    </Row>
  );
}
