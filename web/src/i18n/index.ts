// English UI strings. The language preference key is kept for existing installs.
import { Fragment, createElement, type ReactNode } from "react";
import { en } from "./en";

export type Lang = "en";
export type Key = keyof typeof en;
export const LANGS: readonly Lang[] = ["en"];
export const DICT: Record<Lang, Record<Key, string>> = { en };
export const LANG_KEY = "omher.lang";
/** Each language in its own words, for the picker. */
export const LANG_NAMES: Record<Lang, string> = { en: "English" };
/** The BCP 47 tag for `<html lang>` and dates: zh is Simplified Chinese. */
export const LANG_TAG: Record<Lang, string> = { en: "en" };

/** The first of the system's languages omher speaks (any `zh-*` is zh), else English. */
export function detectLang(prefs: readonly string[] | undefined): Lang {
  void prefs;
  return "en";
}

type Store = Pick<Storage, "getItem">;
const browserStore = (): Storage | undefined => (typeof localStorage === "undefined" ? undefined : localStorage);
const browserPrefs = (): readonly string[] | undefined =>
  typeof navigator === "undefined" ? undefined : navigator.languages?.length ? navigator.languages : [navigator.language];

/** The language to show: `omher.lang` when it names one; else on a first run only (not yet onboarded) the system's
 *  language; an install that already ran without choosing one stays English. */
export function readLang(store: Store | undefined = browserStore(), prefs: readonly string[] | undefined = browserPrefs()): Lang {
  try {
    const v = store?.getItem(LANG_KEY);
    if (LANGS.includes(v as Lang)) return v as Lang;
    if (store && store.getItem("omher.onboarded") !== "1") return detectLang(prefs);
    return "en";
  } catch {
    return "en";
  }
}

/** readLang, and a language picked from the system on first run is saved, so it outlives the first-run card. */
function bootLang(): Lang {
  const store = browserStore();
  const l = readLang(store);
  try {
    if (store && !store.getItem(LANG_KEY) && store.getItem("omher.onboarded") !== "1") store.setItem(LANG_KEY, l);
  } catch {
    /* no storage: the language holds for this run */
  }
  return l;
}

let current: Lang = "en";
export const lang = (): Lang => current;
/** The current language as a locale tag, for `toLocaleDateString` and friends. */
export const locale = (): string => LANG_TAG[current];
/** Switch the language for strings read from now on and tell the page (`<html lang>` picks the CJK glyphs). The
 *  store's `setLanguage` calls it and then re-renders. */
export const setLang = (_l: string) => {
  current = "en";
  if (typeof document !== "undefined") document.documentElement.lang = "en";
};
setLang(bootLang());

/** The string for `key` in English, with its `{slots}` filled. */
export function t(key: Key, vars?: Record<string, string | number>, _l: string = current): string {
  const s = en[key];
  return vars ? s.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k]) : m)) : s;
}

/** `t` for a sentence that holds markup: each `{slot}` takes text or an element (`<code>`, a link), so the
 *  translation keeps its own word order. */
export function tx(key: Key, vars: Record<string, ReactNode>, _l: string = current): ReactNode {
  const parts = en[key].split(/\{(\w+)\}/g);
  return createElement(
    Fragment,
    null,
    ...parts.map((p, i) => (i % 2 === 1 ? createElement(Fragment, { key: i }, p in vars ? vars[p] : `{${p}}`) : p)),
  );
}

/** "Slack, Discord and Telegram" in English. */
export function listText(items: string[], _l: string = current): string {
  return new Intl.ListFormat("en-GB", { type: "conjunction" }).format(items);
}
