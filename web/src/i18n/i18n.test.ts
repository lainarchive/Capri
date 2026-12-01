import { afterEach, describe, expect, it } from "vitest";
import { isValidElement, type ReactElement } from "react";
import { detectLang, DICT, LANG_KEY, LANGS, listText, readLang, setLang, t, tx, type Key } from "./index";

const keys = Object.keys(DICT.en) as Key[];

describe("English strings", () => {
  afterEach(() => setLang("en"));

  it("contains every key and no empty string", () => {
    expect(LANGS).toEqual(["en"]);
    expect(Object.keys(DICT.en).sort()).toEqual([...keys].sort());
    for (const k of keys) expect(DICT.en[k].trim(), k).not.toBe("");
  });

  it("fills slots and leaves missing ones in place", () => {
    expect(t("graph.done", { done: 3, total: 7 })).toBe("3 of 7 done");
    expect(t("graph.done", { done: 3 })).toBe("3 of {total} done");
  });

  it("uses English when a stored or preferred locale is unsupported", () => {
    const store = (v: string | null) => ({ getItem: (k: string) => (k === LANG_KEY ? v : k === "omher.onboarded" ? "1" : null) });
    expect(readLang(store("en"), ["fr"])).toBe("en");
    expect(readLang(store("ko"), ["ja"])).toBe("en");
    expect(readLang(store(null), ["zh-CN"])).toBe("en");
    expect(detectLang(["ko-KR", "ja"])).toBe("en");
  });

  it("sets the document language", () => {
    const doc = { documentElement: { lang: "fr" } };
    const g = globalThis as { document?: unknown };
    const had = g.document;
    g.document = doc;
    try {
      setLang("en");
      expect(doc.documentElement.lang).toBe("en");
    } finally {
      g.document = had;
    }
  });

  it("keeps markup in a tx slot", () => {
    const out = tx("pv.manual", { cmd: "CMD" }) as ReactElement<{ children: unknown[] }>;
    expect(isValidElement(out)).toBe(true);
    const flat = (n: unknown): string =>
      Array.isArray(n) ? n.map(flat).join("") : isValidElement(n) ? flat((n.props as { children?: unknown }).children) : String(n ?? "");
    expect(flat(out.props.children)).toContain("CMD");
  });

  it("joins lists in English", () => {
    expect(listText(["Slack", "Discord", "Telegram"])).toBe("Slack, Discord and Telegram");
  });
});
