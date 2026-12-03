// Settings search: the field at the top of the Settings list finds pages and the settings on them. Each page, and each
// setting row or section heading with a label, is one entry: its title, the page it is on, and an alias string of
// extra words (in the four dictionaries next to the title's key; the Korean, Japanese and Chinese ones carry the
// English words too, so English finds a setting in any language).
//
// Matching: the query and the text are compared as every list search here compares them (`searchKey`: case
// ignored, Unicode composed, so a decomposed (NFD) query matches) and with white space taken out, so "다크 모드"
// finds "다크모드" and the other way round. The query is split into words and every word must be found somewhere in
// the entry. Ranking: the exact title, then a title that starts with the query, then one that holds it, then entries
// whose words all sit in the title or the page name, and last those that need the alias; ties keep the Settings order.
//
// Only what is shown is offered. The pages render one at a time, so the rows cannot be read from the screen; they are
// listed here, each with the same condition its page shows it under (`when`), and the keyboard shortcuts come from
// the same list the General page draws (`shortcuts.ts`). search.test.ts reads the pages' source and fails when a
// labelled row or heading has no entry here, when an entry names a row its page no longer has, or when a row behind
// a platform or mode check is listed without that condition.
import { t, type Key } from "../i18n";
import { searchKey } from "../lib/textMatch";
import { SHORTCUTS } from "./shortcuts";

/** What the conditions read: the platform, the server mode, whether this computer listed its shells, the bots. */
export type SearchCtx = {
  mac: boolean;
  shells: boolean;
  bots: readonly { name: string; display_name: string }[];
};

/** A row shown only on macOS or once this computer's shells are known. */
export type When = "mac" | "shells";

const HOLDS: Record<When, (c: SearchCtx) => boolean> = {
  mac: (c) => c.mac,
  shells: (c) => c.shells,
};

export type RowDef = { title: Key; alias: Key; when?: When };
/** The General page's keyboard rows, from `SHORTCUTS`. */
const KEYBOARD = "keyboard";

/** The labelled rows and headings of each page, in the order the page shows them. */
export const SETTING_ROWS: Record<"accounts" | "bot" | "general" | "sandbox" | "terminal" | "agents" | "providers" | "mcp" | "computer" | "voice" | "phone" | "devin" | "team", readonly (RowDef | typeof KEYBOARD)[]> = {
  accounts: [{ title: "acc.gh.title", alias: "acc.gh.titleAlias" }],
  bot: [
    { title: "bp.persona", alias: "bp.personaAlias" },
    { title: "bp.memory", alias: "bp.memoryAlias" },
    { title: "bp.automations", alias: "bp.automationsAlias" },
    { title: "bp.elsewhere", alias: "bp.elsewhereAlias" },
    { title: "bp.threads", alias: "bp.threadsAlias" },
    { title: "set.profile", alias: "set.profileAlias" },
    { title: "set.profileId", alias: "set.profileIdAlias" },
    { title: "set.model", alias: "set.modelAlias" },
    { title: "set.modelMain", alias: "set.modelMainAlias" },
    { title: "set.reasoning", alias: "set.reasoningAlias" },
    { title: "set.change", alias: "set.changeAlias" },
    { title: "set.work", alias: "set.workAlias" },
    { title: "set.mainChat", alias: "set.mainChatAlias" },
    { title: "set.askBefore", alias: "set.askBeforeAlias" },
    { title: "set.useComputer", alias: "set.useComputerAlias" },
  ],
  general: [
    { title: "set.general", alias: "set.generalAlias" },
    { title: "app.brand", alias: "app.brand" },
    { title: "set.appearance", alias: "set.appearanceAlias" },
    { title: "look.theme", alias: "look.themeAlias" },
    { title: "look.layout", alias: "look.layoutAlias" },
    { title: "look.missionControl", alias: "look.missionControlAlias" },
    { title: "look.reviewMode", alias: "look.reviewModeAlias" },
    { title: "look.commandPalette", alias: "look.commandPaletteAlias" },
    { title: "look.colour", alias: "look.colourAlias" },
    { title: "look.background", alias: "look.backgroundAlias" },
    { title: "look.bubbles", alias: "look.bubblesAlias" },
    { title: "look.size", alias: "look.sizeAlias" },
    { title: "look.reduceTransparency", alias: "look.reduceTransparencyHint" },
    { title: "look.vscodeTheme", alias: "look.vscodeThemeHint" },
    { title: "setup.section", alias: "setup.runAgainHint" },
    { title: "setup.runAgain", alias: "setup.runAgainHint" },
    { title: "lang.title", alias: "lang.titleAlias" },
    { title: "set.notifications", alias: "set.notificationsAlias" },
    { title: "set.notify", alias: "set.notifyAlias" },
    { title: "set.notifyErrors", alias: "set.notifyErrorsAlias" },
    { title: "set.autoResume", alias: "set.autoResume" },
    { title: "sounds.title", alias: "sounds.titleAlias" },
    { title: "disk.setting", alias: "disk.settingAlias" },
    { title: "cpu.setting", alias: "cpu.settingAlias" },
    { title: "set.sidebar", alias: "set.sidebarAlias" },
    { title: "tasks.barSetting", alias: "tasks.barSettingAlias" },
    { title: "set.system", alias: "set.systemAlias" },
    { title: "win.close", alias: "win.closeAlias" },
    { title: "awake.title", alias: "awake.titleAlias" },
    { title: "set.keyboard", alias: "set.keyboardAlias" },
    KEYBOARD,
    { title: "upd.row", alias: "upd.rowAlias" },
    { title: "report.row", alias: "report.rowAlias" },
    { title: "trace.row", alias: "trace.rowAlias" },
  ],
  sandbox: [
    { title: "set.sandboxEnabled", alias: "set.sandboxEnabled" },
    { title: "set.sandboxRuntime", alias: "set.sandboxRuntime" },
    { title: "set.sandboxImage", alias: "set.sandboxImage" },
    { title: "set.sandboxNetworkOn", alias: "set.sandboxNetworkOn" },
    { title: "set.sandboxNetworkOff", alias: "set.sandboxNetworkOff" },
    { title: "set.sandboxTest", alias: "set.sandboxTest" },
  ],
  terminal: [
    { title: "term.theme", alias: "term.themeAlias" },
    { title: "term.text", alias: "term.textAlias" },
    { title: "term.font", alias: "term.fontAlias" },
    { title: "term.fontSize", alias: "term.fontSizeAlias" },
    { title: "term.lineHeight", alias: "term.lineHeightAlias" },
    { title: "term.contrast", alias: "term.contrastAlias" },
    { title: "term.padding", alias: "term.paddingAlias" },
    { title: "term.dim", alias: "term.dimAlias" },
    { title: "term.cursor", alias: "term.cursorAlias" },
    { title: "term.cursorStyle", alias: "term.cursorStyleAlias" },
    { title: "term.blink", alias: "term.blinkAlias" },
    { title: "term.more", alias: "term.moreAlias" },
    { title: "term.defaultShell", alias: "term.defaultShellAlias", when: "shells" },
    { title: "term.scrollback", alias: "term.scrollbackAlias" },
    { title: "term.optionMeta", alias: "term.optionMetaAlias", when: "mac" },
    { title: "term.gpu", alias: "term.gpuAlias" },
    { title: "term.kittyKeys", alias: "term.kittyKeysAlias" },
    { title: "term.images", alias: "term.imagesAlias" },
    { title: "term.agentAsks", alias: "term.agentAsksAlias" },
    { title: "term.ports", alias: "term.portsAlias" },
    { title: "term.folderGit", alias: "term.folderGitAlias" },
    { title: "term.overlapWarn", alias: "term.overlapWarnAlias" },
    { title: "term.claudeHooks", alias: "term.claudeHooksAlias" },
    { title: "term.fileLinks", alias: "term.fileLinksAlias" },
    { title: "term.clipboard", alias: "term.clipboardAlias" },
    { title: "term.copyOnSelect", alias: "term.copyOnSelectAlias" },
    { title: "term.rightClickPaste", alias: "term.rightClickPasteAlias" },
    { title: "term.confirmPaste", alias: "term.confirmPasteAlias" },
    { title: "term.programResume", alias: "term.programResumeAlias" },
    { title: "term.shellIntegration", alias: "term.shellIntegrationAlias" },
    { title: "term.osc52", alias: "term.osc52Alias" },
    { title: "term.history", alias: "term.historyAlias" },
    { title: "term.keepHistory", alias: "term.keepHistoryAlias" },
    { title: "term.keepOnUpdate", alias: "term.keepOnUpdateAlias", when: "mac" },
    { title: "term.undoClose", alias: "term.undoCloseAlias" },
  ],
  agents: [
    { title: "ag.offered", alias: "ag.offeredAlias" },
    { title: "ag.yours", alias: "ag.yoursAlias" },
  ],
  computer: [
    { title: "cu.thisComputer", alias: "cu.thisComputerAlias" },
    { title: "cu.bots", alias: "cu.botsAlias" },
  ],
  providers: [
    { title: "provider.title", alias: "provider.title" },
    { title: "provider.kind", alias: "provider.kind" },
    { title: "provider.name", alias: "provider.name" },
    { title: "provider.baseUrl", alias: "provider.baseUrl" },
    { title: "provider.apiKey", alias: "provider.apiKey" },
    { title: "provider.models", alias: "provider.models" },
    { title: "provider.pricePerMtok", alias: "provider.pricePerMtok" },
    { title: "provider.enabled", alias: "provider.enabled" },
    { title: "provider.configured", alias: "provider.configured" },
    { title: "provider.pool", alias: "provider.pool" },
    { title: "provider.pools", alias: "provider.pools" },
    { title: "provider.tokenLimits", alias: "provider.tokenLimits" },
    { title: "ollama.title", alias: "ollama.title" },
    { title: "ollama.notRunning", alias: "ollama.download" },
    { title: "ollama.pull", alias: "ollama.title" },
  ],
  voice: [
    { title: "voice.provider", alias: "voice.providerHint" },
    { title: "voice.model", alias: "voice.modelHint" },
  ],
  phone: [{ title: "phone.enable", alias: "phone.enableAlias" }],
  devin: [
    { title: "devin.apiKey", alias: "devin.apiKeyAlias" },
    { title: "devin.orgId", alias: "devin.orgIdAlias" },
    { title: "devin.botId", alias: "devin.botIdAlias" },
    { title: "devin.sessionId", alias: "devin.sessionIdAlias" },
  ],
  mcp: [
    { title: "mcp.title", alias: "mcp.title" },
    { title: "mcp.name", alias: "mcp.name" },
    { title: "mcp.transport", alias: "mcp.transport" },
    { title: "mcp.command", alias: "mcp.command" },
    { title: "mcp.url", alias: "mcp.url" },
    { title: "mcp.arguments", alias: "mcp.arguments" },
    { title: "mcp.environment", alias: "mcp.environment" },
    { title: "mcp.headers", alias: "mcp.headers" },
    { title: "mcp.enabled", alias: "mcp.enabled" },
    { title: "mcp.configured", alias: "mcp.configured" },
  ],
  team: [],
};

/** The App pages, in the Settings list's order (Accounts and the bots come before them). */
const APP_PAGES = [
  { id: "general", title: "set.general", alias: "set.generalAlias" },
  { id: "sandbox", title: "set.sandbox", alias: "set.sandbox" },
  { id: "terminal", title: "set.terminal", alias: "set.terminalAlias" },
  { id: "agents", title: "set.agents", alias: "set.agentsAlias" },
  { id: "providers", title: "set.providers", alias: "set.providersAlias" },
  { id: "voice", title: "set.voice", alias: "set.voiceAlias" },
  { id: "mcp", title: "set.mcp", alias: "set.mcpAlias" },
  { id: "computer", title: "set.computer", alias: "set.computerAlias" },
  { id: "phone", title: "set.phone", alias: "set.phoneAlias" },
  { id: "devin", title: "set.devin", alias: "set.devinAlias" },
  { id: "team", title: "set.team", alias: "set.team" },
] as const satisfies readonly { id: keyof typeof SETTING_ROWS; title: Key; alias: Key }[];

export type SearchEntry = {
  /** Unique in the list. */
  id: string;
  /** The Settings page it opens (`openSettings`). */
  page: string;
  title: string;
  /** The page it is on (for a page: its group in the list). */
  where: string;
  alias: string;
  /** The row's title as the page shows it, to scroll to; none for a page. */
  row?: string;
};

/** Every entry the Settings list offers now, in its order. */
export function settingsEntries(c: SearchCtx): SearchEntry[] {
  const out: SearchEntry[] = [];
  const rows = (page: string, where: string, defs: readonly (RowDef | typeof KEYBOARD)[]) => {
    for (const d of defs) {
      if (d === KEYBOARD) {
        for (const [keys, what] of SHORTCUTS) {
          const title = t(what);
          out.push({ id: `${page}:${what}`, page, title, where, alias: `${keys} ${t("set.keyboardAlias")}`, row: title });
        }
      } else if (!d.when || HOLDS[d.when](c)) {
        const title = t(d.title);
        out.push({ id: `${page}:${d.title}`, page, title, where, alias: t(d.alias), row: title });
      }
    }
  };
  const accounts = t("nav.accounts");
  out.push({ id: "accounts", page: "accounts", title: accounts, where: t("set.you"), alias: t("nav.accountsAlias") });
  rows("accounts", accounts, SETTING_ROWS.accounts);
  out.push({ id: "bots", page: "bots", title: t("set.allBots"), where: t("set.bots"), alias: t("set.allBotsAlias") });
  for (const b of c.bots) {
    const page = `bot:${b.name}`;
    out.push({ id: page, page, title: b.display_name, where: t("set.bots"), alias: `${b.name} ${t("set.botPageAlias")}` });
    rows(page, b.display_name, SETTING_ROWS.bot);
  }
  for (const p of APP_PAGES) {
    const title = t(p.title);
    out.push({ id: p.id, page: p.id, title, where: t("set.app"), alias: t(p.alias) });
    rows(p.id, title, SETTING_ROWS[p.id]);
  }
  return out;
}

/** `text` as the search compares it: `searchKey`, white space taken out. */
const flat = (text: string) => searchKey(text).replace(/\s+/gu, "");

/** Where `e` ranks for `query` (0 first), or `null` when some word of the query is not in it. */
export function rank(e: SearchEntry, query: string): number | null {
  const words = searchKey(query).split(/\s+/u).filter(Boolean).map(flat);
  if (!words.length) return null;
  const title = flat(e.title);
  const where = flat(e.where);
  const alias = flat(e.alias);
  if (!words.every((w) => title.includes(w) || where.includes(w) || alias.includes(w))) return null;
  const q = words.join("");
  if (title === q) return 0;
  if (title.startsWith(q)) return 1;
  if (title.includes(q)) return 2;
  if (words.every((w) => title.includes(w) || where.includes(w))) return 3;
  return 4;
}

/** The entries `query` finds, best first, ties in the Settings order. */
export function searchSettings(entries: readonly SearchEntry[], query: string): SearchEntry[] {
  return entries
    .map((e, i) => ({ e, i, r: rank(e, query) }))
    .filter((x): x is { e: SearchEntry; i: number; r: number } => x.r !== null)
    .sort((a, b) => a.r - b.r || a.i - b.i)
    .map((x) => x.e);
}
