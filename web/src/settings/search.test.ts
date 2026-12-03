import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { DICT, LANGS, type Key } from "../i18n";
import { rank, searchSettings, settingsEntries, SETTING_ROWS, type SearchCtx, type SearchEntry, type When } from "./search";
import { SHORTCUTS } from "./shortcuts";

const ctx = (over: Partial<SearchCtx> = {}): SearchCtx => ({
  mac: true,
  shells: true,
  bots: [{ name: "kami", display_name: "Kami" }],
  ...over,
});
const titles = (q: string, c = ctx()) => searchSettings(settingsEntries(c), q).map((e) => `${e.title} · ${e.where}`);
const entry = (title: string, where = "", alias = ""): SearchEntry => ({ id: title, page: "general", title, where, alias });

describe("Settings search: matching and ranking", () => {
  it("finds a page and its settings, the page first", () => {
    const got = titles("terminal");
    expect(got[0]).toBe("Terminal · App");
    expect(got).toContain("Font · Terminal");
  });

  it("needs every word of the query somewhere in the entry", () => {
    // "font" in the title, "terminal" in the page name
    expect(titles("terminal font")).toEqual(expect.arrayContaining(["Font · Terminal", "Font size · Terminal"]));
    expect(titles("terminal font")).not.toContain("Text size · General");
    expect(rank(entry("Font", "Terminal"), "font zzz")).toBeNull();
    expect(rank(entry("Font", "Terminal"), "   ")).toBeNull();
  });

  it("ranks the exact title, then a title starting with or holding the query, then the page name, then the alias", () => {
    const list = [
      entry("Text size", "General", "font zoom"), // alias only
      entry("Line height", "Font"), // the page name only
      entry("Default font", "Terminal"), // holds it
      entry("Font size", "Terminal"), // starts with it
      entry("Font", "Terminal"), // exact
    ];
    expect(searchSettings(list, "font").map((e) => e.title)).toEqual(["Font", "Font size", "Default font", "Line height", "Text size"]);
    expect(list.map((e) => rank(e, "FONT"))).toEqual([4, 3, 2, 1, 0]);
  });

  it("keeps the Settings order between entries that rank the same", () => {
    const got = searchSettings(settingsEntries(ctx()), "paste").map((e) => e.title);
    expect(got.indexOf("Right-click pastes")).toBeLessThan(got.indexOf("Confirm multi-line paste"));
  });

  it("ignores white space in a query and the matching alias", () => {
    for (const q of ["dark mode", "darkmode", "dark  mode"]) expect(titles(q), q).toContain("Theme · General");
  });

  it("matches a decomposed (NFD) query and letter case as typed", () => {
    const normalized = entry("Café", "General");
    expect(searchSettings([normalized], "cafe\u0301").map((e) => e.title)).toEqual(["Café"]);
    expect(titles("FoNt")[0]).toBe("Font · Terminal");
  });

  it("finds English words through the aliases", () => {
    expect(titles("font")).toContain("Font · Terminal");
    expect(titles("clipboard")).toContain("Clipboard · Terminal");
  });

  it("puts alias-only hits after title hits", () => {
    const got = searchSettings(settingsEntries(ctx()), "tray");
    const r = got.map((e) => rank(e, "tray"));
    expect(r).toEqual([...r].sort((a, b) => (a ?? 0) - (b ?? 0)));
    expect(got.find((e) => e.title === "When the window closes")).toBeTruthy();
    expect(rank(got.find((e) => e.title === "When the window closes")!, "tray")).toBe(4);
  });

  it("offers each agent's page and its settings under the agent's name", () => {
    expect(titles("kami")[0]).toBe("Kami · Capri");
    expect(titles("persona")).toContain("Persona · Kami");
    expect(titles("main model")).toEqual(["Main chat model · Kami"]);
    expect(titles("persona", ctx({ bots: [] }))).toEqual([]);
  });

  it("finds the new layout features by their names and aliases", () => {
    expect(titles("mission control")).toContain("Mission Control · General");
    expect(titles("review mode")).toContain("Review mode · General");
    expect(titles("command palette")).toContain("Command palette · General");
  });

  it("finds Phone settings by their page name and access switch", () => {
    expect(titles("phone")[0]).toBe("Phone · App");
    expect(titles("remote pairing")).toContain("Phone · App");
    expect(titles("phone access")).toContain("Allow phone access · Phone");
  });

  it("finds the Team page from the Settings navigation", () => {
    expect(titles("team")[0]).toBe("Team · App");
  });
});

describe("Settings search: only what is shown is offered", () => {
  it("offers a macOS-only row on macOS only", () => {
    expect(titles("option")).toContain("Option as Meta · Terminal");
    expect(titles("option", ctx({ mac: false }))).not.toContain("Option as Meta · Terminal");
  });

  it("offers the computer sections", () => {
    expect(titles("change server")).toEqual([]);
    expect(titles("this computer")).toContain("This computer · Computer");
  });

  it("offers Default shell once this computer's shells are known", () => {
    expect(titles("default shell")[0]).toBe("Default shell · Terminal");
    expect(titles("default shell", ctx({ shells: false }))).not.toContain("Default shell · Terminal");
  });

  it("takes the keyboard rows from the same list the General page draws", () => {
    const keys = settingsEntries(ctx()).filter((e) => e.id.startsWith("general:key."));
    expect(keys.map((e) => e.id)).toEqual(SHORTCUTS.map(([, what]) => `general:${what}`));
    expect(titles("shortcut split")).toContain("Split the terminal right · down · General");
  });

  it("gives every entry a unique id and a title and alias in English", () => {
    const ids = settingsEntries(ctx()).map((e) => e.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const defs of Object.values(SETTING_ROWS)) {
      for (const d of defs) {
        if (typeof d === "string") continue;
        for (const l of LANGS) {
          expect(DICT[l][d.title], `${l} ${d.title}`).toBeTruthy();
          expect(DICT[l][d.alias], `${l} ${d.alias}`).toBeTruthy();
        }
      }
    }
  });
});

// ---------------------------------------------------------------------------------------------------------------
// Registry completeness: the pages' own source, read as text
// ---------------------------------------------------------------------------------------------------------------

const SRC = join(__dirname, "..");
// line ends as the repository has them: a Windows checkout may hold CRLF, and guard() below matches across lines
const read = (p: string) => readFileSync(join(SRC, p), "utf-8").replace(/\r\n/g, "\n");
const slot = read("settings/Settings.slot.tsx");
const between = (text: string, from: string, to?: string) => {
  const a = text.indexOf(from);
  const b = to ? text.indexOf(to, a) : text.length;
  expect(a, from).toBeGreaterThanOrEqual(0);
  return text.slice(a, b);
};

/** Each page's source, as the page is drawn: its own component and the parts it renders. */
const PAGE_SOURCE: Record<keyof typeof SETTING_ROWS, string[]> = {
  accounts: [read("settings/accounts/AccountsPage.tsx"), read("settings/accounts/GithubAccounts.tsx")],
  bot: [read("settings/BotSections.tsx"), between(slot, "function BotPage(", "function BotsPage(")],
  general: [
    between(slot, "function GeneralPage(", "function AutoResumeToggle("),
    between(slot, "function AutoResumeToggle(", "function SandboxPage("),
    read("settings/Appearance.tsx"),
    between(slot, "function UpdatesRow(", "function ReportRow("),
    between(slot, "function ReportRow(", "const two"),
    between(slot, "function TraceRow("),
  ],
  sandbox: [between(slot, "function SandboxPage(", "function UpdatesRow(")],
  terminal: [read("settings/terminal/TerminalPage.tsx")],
  agents: [read("settings/agents/AgentsPage.tsx")],
  computer: [read("settings/computer/ComputerPage.tsx")],
  providers: [read("settings/providers/ProvidersPage.tsx")],
  mcp: [read("settings/providers/McpPage.tsx")],
  voice: [read("settings/voice/VoicePage.tsx")],
  phone: [read("settings/phone/PhonePage.tsx")],
  devin: [read("settings/devin/DevinPage.tsx")],
  team: [],
};

/** Labels on a page that are not entries, and why. */
const NOT_OFFERED: Partial<Record<keyof typeof SETTING_ROWS, Record<string, string>>> = {
  accounts: { "nav.accounts": "the page's own title: the page is the entry" },
  agents: { "ag.addTitle": "the add form's heading, shown only while the form is open" },
  sandbox: { "set.sandbox": "the page's own title: the page is the entry" },
  voice: { "voice.title": "the page's own title: the page is the entry" },
  phone: { "phone.title": "the page's own title: the page is the entry" },
  devin: { "devin.title": "the page's own title: the page is the entry" },
  computer: {
    "set.computer": "the page's own title: the page is the entry",
    "cu.cannotTell": "a status line: what Hermes reported",
    "cu.platform": "shown only once Hermes answered",
    "cu.driver": "shown only once Hermes answered, on a supported platform",
    "cu.accessibility": "shown only once Hermes answered, on macOS with the driver",
    "cu.screenRecording": "shown only once Hermes answered, on macOS with the driver",
    "cu.hermesSaid": "an error line",
    "cu.unsupported": "a status line: this platform has no computer use",
  },
};

type Found = { key: string; at: number; text: string };

/** The i18n keys a page's source uses as a setting row's label or a section heading, with where each sits. */
function labels(text: string): Found[] {
  const out: Found[] = [];
  const add = (re: RegExp) => {
    for (const m of text.matchAll(re)) out.push({ key: m[1], at: m.index ?? 0, text });
  };
  // <Row title={t("key")} …>, the tag's own title
  for (const m of text.matchAll(/<Row\b/g)) {
    const tag = text.slice(m.index, text.indexOf(">", text.indexOf("title=", m.index)));
    const title = /title=\{t\(([\s\S]*?)\)\}/.exec(tag);
    if (title && !tag.slice(4).includes("<")) {
      for (const key of title[1].matchAll(/"([\w.-]+)"/g)) out.push({ key: key[1], at: m.index ?? 0, text });
    }
  }
  // a row written out: <div className="st-k"><b>{t("key")}</b>
  add(/className="st-k[^"]*">\s*<b[^>]*>\{t\("([\w.-]+)"\)\}/g);
  // Appearance switches label the rows through a key/translation-key tuple.
  add(/\["(?:missionControl|reviewMode|commandPalette)",\s*"([\w.-]+)"\]/g);
  for (const m of text.matchAll(/className="st-k[^"]*">\s*<b[^>]*>\{[^}]*?\?\s*t\("([\w.-]+)"\)\s*:\s*t\("([\w.-]+)"\)\}/g)) {
    out.push({ key: m[1], at: m.index ?? 0, text }, { key: m[2], at: m.index ?? 0, text });
  }
  // a section heading, plain or with its label in a span
  add(/className="st-gh[^"]*">\s*(?:<span>)?\{t\("([\w.-]+)"\)/g);
  // Accounts › GitHub's heading
  add(/className="acc-gh">[\s\S]{0,200}?<b>\{t\("([\w.-]+)"\)\}<\/b>/g);
  return out;
}

/** The condition a label sits behind in its source, from the checks the pages use. */
function guard(f: Found): When | undefined {
  const before = f.text.slice(Math.max(0, f.at - 160), f.at);
  if (/isMac(Platform)?\(\) && \(\s*$/.test(before)) return "mac";
  if (/shells && shells\.length > 0 && \(\s*$/.test(before)) return "shells";
  return undefined;
}

describe("Settings search: the registry covers every labelled row", () => {
  for (const [page, sources] of Object.entries(PAGE_SOURCE) as [keyof typeof SETTING_ROWS, string[]][]) {
    it(`${page}: every label has an entry with its page's condition, and every entry is on the page`, () => {
      const found = sources.flatMap(labels);
      const defs = SETTING_ROWS[page].filter((d) => typeof d !== "string");
      const skip = NOT_OFFERED[page] ?? {};
      const listed = new Map(defs.map((d) => [d.title as string, d.when]));
      for (const f of found) {
        if (f.key in skip) continue;
        expect(listed.has(f.key), `${page}: "${f.key}" is a labelled row with no search entry`).toBe(true);
        expect(listed.get(f.key), `${page}: "${f.key}" is shown under a condition its entry does not carry`).toBe(guard(f));
      }
      const keys = new Set(found.map((f) => f.key));
      for (const d of defs) expect(keys.has(d.title), `${page}: entry "${d.title}" names a row the page no longer has`).toBe(true);
      for (const k of Object.keys(skip)) expect(keys.has(k), `${page}: NOT_OFFERED "${k}" is not on the page`).toBe(true);
    });
  }

  it("covers the keyboard rows through SHORTCUTS, not one by one", () => {
    const general = between(slot, "function GeneralPage(");
    expect(general).toContain("{SHORTCUTS.map(([keys, what]) => (");
    expect(general).toContain("<Row key={keys} title={t(what)}>");
  });

  it("a labelled row the registry lacks fails the check", () => {
    const page = 'function GeneralPage() {\n  <Row title={t("set.brandNew")} hint={t("x")}>';
    expect(labels(page).map((f) => f.key)).toEqual(["set.brandNew"]);
    expect(SETTING_ROWS.general.some((d) => typeof d !== "string" && (d.title as string) === "set.brandNew")).toBe(false);
    const mac = 'x\n        {isMac() && (\n          <Row title={t("term.optionMeta")} hints={[]}>';
    expect(labels(mac).map(guard)).toEqual(["mac"]);
  });
});

// the alias keys are typed: a key that is not in the dictionaries does not compile
const _typed: Key[] = Object.values(SETTING_ROWS).flatMap((d) => d.flatMap((x) => (typeof x === "string" ? [] : [x.title, x.alias])));
void _typed;
