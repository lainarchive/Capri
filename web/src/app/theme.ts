import { useEffect, useState } from "react";
import type { Look, Theme } from "../state/store";
import { BACKGROUND_EVENT, backgroundImage, readCustomBackground } from "../theme/backgrounds";
import { applyVSCodeTheme, readVSCodeTheme, VSCODE_THEME_EVENT } from "../theme/vscodeTheme";

const query = () => (typeof window !== "undefined" && window.matchMedia ? window.matchMedia("(prefers-color-scheme: light)") : null);
const transparencyQuery = () => (typeof window !== "undefined" && window.matchMedia ? window.matchMedia("(prefers-reduced-transparency: reduce)") : null);

export function resolveTheme(theme: Theme): "dark" | "light" {
  if (theme !== "system") return theme;
  return query()?.matches ? "light" : "dark";
}

/** The theme in force, live: under "system" it changes when the OS goes light or dark, so what is drawn from it
 *  (a session terminal's colours) follows the page instead of keeping the theme the app started in. */
export function useResolvedTheme(theme: Theme): "dark" | "light" {
  const [, bump] = useState(0);
  useEffect(() => {
    if (theme !== "system") return;
    const mq = query();
    const on = () => bump((n) => n + 1);
    mq?.addEventListener("change", on);
    return () => mq?.removeEventListener("change", on);
  }, [theme]);
  return resolveTheme(theme);
}

/** Writes the look to the matching <html> data attributes. */
export function applyLookAttributes(root: { dataset: DOMStringMap }, look: Look) {
  root.dataset.palette = look.palette;
  root.dataset.bubbles = look.bubbles;
  root.dataset.text = look.text;
  root.dataset.layout = look.layout;
}

export function useLookAttributes(look: Look) {
  useEffect(() => {
    applyLookAttributes(document.documentElement, look);
  }, [look.palette, look.bubbles, look.text, look.layout]);
}

export function resolveReducedTransparency(preference: boolean | null, system: boolean): boolean {
  return preference ?? system;
}

export function applyReducedTransparencyAttribute(root: { dataset: DOMStringMap }, preference: boolean | null, system: boolean) {
  root.dataset.reduceTransparency = String(resolveReducedTransparency(preference, system));
}

export function useReducedTransparencyAttribute(preference: boolean | null) {
  useEffect(() => {
    const mq = transparencyQuery();
    const apply = () => applyReducedTransparencyAttribute(document.documentElement, preference, mq?.matches ?? false);
    apply();
    mq?.addEventListener("change", apply);
    return () => mq?.removeEventListener("change", apply);
  }, [preference]);
}

export function usePrefersReducedTransparency(): boolean {
  const [prefers, setPrefers] = useState(() => transparencyQuery()?.matches ?? false);
  useEffect(() => {
    const mq = transparencyQuery();
    if (!mq) return;
    const apply = () => setPrefers(mq.matches);
    apply();
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, []);
  return prefers;
}

export function useVSCodeTheme() {
  useEffect(() => {
    const apply = () => applyVSCodeTheme(document.documentElement, readVSCodeTheme());
    apply();
    window.addEventListener(VSCODE_THEME_EVENT, apply);
    return () => window.removeEventListener(VSCODE_THEME_EVENT, apply);
  }, []);
}

/** Puts the chosen wallpaper behind the window (<html data-bg> and --capri-wallpaper); re-reads an imported image. */
export function applyBackground(root: HTMLElement, id: string, custom: string | null) {
  const image = backgroundImage(id, custom);
  if (image) {
    root.dataset.bg = id;
    root.style.setProperty("--capri-wallpaper", 'url("' + image.replace(/"/g, "%22") + '")');
  } else {
    delete root.dataset.bg;
    root.style.removeProperty("--capri-wallpaper");
  }
}

export function useBackground(id: string) {
  useEffect(() => {
    const apply = () => applyBackground(document.documentElement, id, readCustomBackground());
    apply();
    window.addEventListener(BACKGROUND_EVENT, apply);
    return () => window.removeEventListener(BACKGROUND_EVENT, apply);
  }, [id]);
}

/** Writes the resolved theme to <html data-theme>; "system" follows the OS live. */
export function useThemeAttribute(theme: Theme) {
  useEffect(() => {
    const apply = () => {
      document.documentElement.dataset.theme = resolveTheme(theme);
    };
    apply();
    if (theme !== "system") return;
    const mq = query();
    mq?.addEventListener("change", apply);
    return () => mq?.removeEventListener("change", apply);
  }, [theme]);
}
