export const VSCODE_THEME_KEY = "capri.theme.vscode";
export const VSCODE_THEME_EVENT = "capri-vscode-theme";

type Token = "--bg" | "--body" | "--muted" | "--accent" | "--line" | "--raise";
export type VSCodeThemeTokens = Partial<Record<Token, string>>;
const TOKENS: Token[] = ["--bg", "--body", "--muted", "--accent", "--line", "--raise"];
const DERIVED = ["--g-accent", "--a1", "--a2", "--a3"];

function record(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function stripComments(source: string): string {
  let result = "";
  let quoted = false;
  let escaped = false;
  for (let i = 0; i < source.length; i++) {
    const char = source[i];
    if (quoted) {
      result += char;
      if (escaped) escaped = false;
      else if (char === "\\") escaped = true;
      else if (char === '"') quoted = false;
      continue;
    }
    if (char === '"') {
      quoted = true;
      result += char;
    } else if (char === "/" && source[i + 1] === "/") {
      result += " ";
      i += 2;
      while (i < source.length && source[i] !== "\n" && source[i] !== "\r") i++;
      i--;
    } else if (char === "/" && source[i + 1] === "*") {
      const end = source.indexOf("*/", i + 2);
      if (end < 0) throw new SyntaxError("Unterminated comment");
      result += " ";
      i = end + 1;
    } else result += char;
  }
  return result;
}

function stripTrailingCommas(source: string): string {
  let result = "";
  let quoted = false;
  let escaped = false;
  for (let i = 0; i < source.length; i++) {
    const char = source[i];
    if (quoted) {
      result += char;
      if (escaped) escaped = false;
      else if (char === "\\") escaped = true;
      else if (char === '"') quoted = false;
      continue;
    }
    if (char === '"') {
      quoted = true;
      result += char;
    } else if (char === ",") {
      let next = i + 1;
      while (/\s/.test(source[next] ?? "")) next++;
      if (source[next] !== "}" && source[next] !== "]") result += char;
    } else result += char;
  }
  return result;
}

function cssColor(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  const color = value.trim();
  if (!color || color.length > 80 || /[;{}]/.test(color)) return undefined;
  if (typeof CSS !== "undefined" && typeof CSS.supports === "function") return CSS.supports("color", color) ? color : undefined;
  return /^#(?:[\da-f]{3}|[\da-f]{4}|[\da-f]{6}|[\da-f]{8})$/i.test(color) ||
    /^(?:rgb|rgba|hsl|hsla)\([^;{}]+\)$/i.test(color) ||
    /^(?:transparent|currentcolor)$/i.test(color) ? color : undefined;
}

export function mapVSCodeTheme(value: unknown): VSCodeThemeTokens {
  if (!record(value) || !record(value.colors)) throw new Error("Theme colors are missing");
  const colors = value.colors;
  const pick = (...keys: string[]) => keys.map((key) => cssColor(colors[key])).find((color) => color !== undefined);
  const tokens: VSCodeThemeTokens = {};
  const entries: [Token, string | undefined][] = [
    ["--bg", pick("editor.background")],
    ["--body", pick("editor.foreground")],
    ["--muted", pick("descriptionForeground")],
    ["--accent", pick("focusBorder", "button.background")],
    ["--line", pick("panel.border", "editorGroup.border")],
    ["--raise", pick("editorWidget.background")],
  ];
  for (const [token, color] of entries) if (color) tokens[token] = color;
  return tokens;
}

export function parseVSCodeTheme(source: string): VSCodeThemeTokens {
  const jsonc = stripTrailingCommas(stripComments(source.replace(/^\uFEFF/, "")));
  return mapVSCodeTheme(JSON.parse(jsonc));
}

export function importVSCodeThemeText(source: string, persist: (theme: VSCodeThemeTokens) => void): boolean {
  try {
    persist(parseVSCodeTheme(source));
    return true;
  } catch {
    return false;
  }
}

export function readVSCodeTheme(): VSCodeThemeTokens | null {
  try {
    if (typeof localStorage === "undefined") return null;
    const value: unknown = JSON.parse(localStorage.getItem(VSCODE_THEME_KEY) ?? "null");
    if (!record(value)) return null;
    const theme: VSCodeThemeTokens = {};
    for (const token of TOKENS) {
      const color = cssColor(value[token]);
      if (color) theme[token] = color;
    }
    return Object.keys(theme).length ? theme : null;
  } catch {
    return null;
  }
}

export function applyVSCodeTheme(root: HTMLElement, theme: VSCodeThemeTokens | null): void {
  for (const token of [...TOKENS, ...DERIVED]) root.style.removeProperty(token);
  if (!theme) return;
  for (const token of TOKENS) {
    const color = theme[token];
    if (color) root.style.setProperty(token, color);
  }
  if (theme["--accent"]) {
    const accent = theme["--accent"];
    root.style.setProperty("--a1", accent);
    root.style.setProperty("--a2", accent);
    root.style.setProperty("--a3", accent);
    root.style.setProperty("--g-accent", `linear-gradient(120deg, ${accent}, ${accent})`);
  }
}

export function saveVSCodeTheme(theme: VSCodeThemeTokens): void {
  localStorage.setItem(VSCODE_THEME_KEY, JSON.stringify(theme));
  if (typeof window !== "undefined") window.dispatchEvent(new Event(VSCODE_THEME_EVENT));
}

export function resetVSCodeTheme(): void {
  try {
    if (typeof localStorage !== "undefined") localStorage.removeItem(VSCODE_THEME_KEY);
  } catch {
    /* no storage */
  }
  if (typeof window !== "undefined") window.dispatchEvent(new Event(VSCODE_THEME_EVENT));
}
