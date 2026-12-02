import { afterEach, describe, expect, it, vi } from "vitest";
import { applyVSCodeTheme, importVSCodeThemeText, mapVSCodeTheme, parseVSCodeTheme, readVSCodeTheme, resetVSCodeTheme, saveVSCodeTheme, VSCODE_THEME_KEY, type VSCodeThemeTokens } from "./vscodeTheme";

afterEach(() => vi.unstubAllGlobals());

describe("VS Code themes", () => {
  it("parses JSONC comments and trailing commas", () => {
    expect(parseVSCodeTheme(`{
      // Dracula
      "colors": {
        "editor.background": "#282a36",
        "editor.foreground": "#f8f8f2",
      },
    }`)).toEqual({ "--bg": "#282a36", "--body": "#f8f8f2" });
  });

  it("uses fallback colors and skips missing keys", () => {
    expect(mapVSCodeTheme({ colors: {
      "button.background": "#ff79c6",
      "editorGroup.border": "#44475a",
      "editorWidget.background": "#343746",
    } })).toEqual({
      "--accent": "#ff79c6",
      "--line": "#44475a",
      "--raise": "#343746",
    });
  });

  it("reports invalid JSON without persisting or applying a partial theme", () => {
    const apply = vi.fn((_theme: VSCodeThemeTokens) => undefined);
    const root = { style: { setProperty: vi.fn(), removeProperty: vi.fn() } } as unknown as HTMLElement;
    expect(importVSCodeThemeText(`{"colors": { "editor.background": "#282a36", }`, (theme) => {
      apply(theme);
      applyVSCodeTheme(root, theme);
    })).toBe(false);
    expect(apply).not.toHaveBeenCalled();
    expect(root.style.setProperty).not.toHaveBeenCalled();
  });

  it("applies and clears imported tokens", () => {
    const root = { style: { setProperty: vi.fn(), removeProperty: vi.fn() } } as unknown as HTMLElement;
    applyVSCodeTheme(root, { "--accent": "#ff79c6" });
    expect(root.style.setProperty).toHaveBeenCalledWith("--accent", "#ff79c6");
    expect(root.style.setProperty).toHaveBeenCalledWith("--g-accent", "linear-gradient(120deg, #ff79c6, #ff79c6)");
    applyVSCodeTheme(root, null);
    expect(root.style.removeProperty).toHaveBeenCalledWith("--bg");
  });

  it("stores imported colors locally and resets them", () => {
    const storage = {
      getItem: vi.fn().mockReturnValue(JSON.stringify({ "--bg": "#282a36" })),
      setItem: vi.fn(),
      removeItem: vi.fn(),
    };
    vi.stubGlobal("localStorage", storage);
    const theme = { "--bg": "#282a36" } as VSCodeThemeTokens;

    saveVSCodeTheme(theme);
    expect(storage.setItem).toHaveBeenCalledWith(VSCODE_THEME_KEY, JSON.stringify(theme));
    expect(readVSCodeTheme()).toEqual(theme);
    resetVSCodeTheme();
    expect(storage.removeItem).toHaveBeenCalledWith(VSCODE_THEME_KEY);
  });
});
