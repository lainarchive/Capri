// Settings > General > Appearance: theme, colour set, bubble style and text size, with a live preview.
// The choices only change how Capri looks on this computer (saved in localStorage).
import { useRef, useState } from "react";
import { BACKGROUNDS, importBackground, readCustomBackground } from "../theme/backgrounds";
import { importVSCodeThemeText, readVSCodeTheme, resetVSCodeTheme, saveVSCodeTheme } from "../theme/vscodeTheme";
import { useStore, PALETTES, BUBBLE_STYLES, type BubbleStyle, type Layout, type Palette, type TextSize, type Theme } from "../state/store";
import { Seg } from "../chat/model/Seg";
import { t, tx, type Key } from "../i18n";
import { Toggle } from "../pages/kit";
import { isMacPlatform } from "../lib/power";
import { usePrefersReducedTransparency } from "../app/theme";

const PALETTE_NAME: Record<Exclude<Palette, "omh" | "tahoe">, Key> = {
  graphite: "look.graphite",
  ocean: "look.ocean",
  forest: "look.forest",
  sunset: "look.sunset",
  rose: "look.rose",
};
const paletteName = (p: Palette) => (p === "omh" ? "Orchid" : p === "tahoe" ? "Tahoe Glass" : t(PALETTE_NAME[p]));
const BUBBLE_NAME: Record<BubbleStyle, Key> = { soft: "look.soft", solid: "look.solid", open: "look.open" };
const BUBBLE_HINT: Record<BubbleStyle, Key> = { soft: "look.softHint", solid: "look.solidHint", open: "look.openHint" };
const THEMES: { value: Theme; label: Key }[] = [
  { value: "system", label: "look.system" },
  { value: "dark", label: "look.dark" },
  { value: "light", label: "look.light" },
];
const SIZES: { value: TextSize; label: Key }[] = [
  { value: "small", label: "look.small" },
  { value: "medium", label: "look.medium" },
  { value: "large", label: "look.large" },
];
const LAYOUTS: { value: Layout; label: Key }[] = [
  { value: "omher", label: "look.omher" },
  { value: "codex", label: "look.codex" },
  { value: "rail", label: "look.rail" },
];
const opts = <V extends string>(list: { value: V; label: Key }[]) => list.map((o) => ({ value: o.value, label: t(o.label) }));

export function Appearance() {
  const s = useStore();
  const look = s.ui.look;
  const shortcut = isMacPlatform();
  const systemReduceTransparency = usePrefersReducedTransparency();
  const themeFile = useRef<HTMLInputElement>(null);
  const [custom, setCustom] = useState(readCustomBackground);
  const [importFailed, setImportFailed] = useState(false);
  const [themeImported, setThemeImported] = useState(() => !!readVSCodeTheme());
  const [themeImportError, setThemeImportError] = useState("");
  const tiles = [
    { id: "default", name: t("look.bgDefault"), thumb: null as string | null },
    ...BACKGROUNDS.map((background) => ({ id: background.id, name: t(background.name), thumb: background.thumb as string | null })),
    ...(custom ? [{ id: "custom", name: t("look.bgCustom"), thumb: custom as string | null }] : []),
  ];
  const onImport = async (file: File | undefined) => {
    if (!file) return;
    const ok = await importBackground(file);
    setImportFailed(!ok);
    if (!ok) return;
    setCustom(readCustomBackground());
    s.setLook({ background: "custom" });
  };
  const onThemeImport = async (file: File | undefined) => {
    if (!file) return;
    try {
      const ok = importVSCodeThemeText(await file.text(), saveVSCodeTheme);
      setThemeImportError(ok ? "" : t("look.vscodeThemeError"));
      if (ok) setThemeImported(!!readVSCodeTheme());
    } catch {
      setThemeImportError(t("look.vscodeThemeError"));
    }
  };
  return (
    <div className="ap" data-testid="appearance">
      <div className="ap-preview" aria-hidden="true" data-testid="appearance-preview">
        <div className="msg u">
          <div className="b">{t("look.pvAsk")}</div>
        </div>
        <div className="msg a">
          <div className="b md">
            <p>{tx("look.pvAnswer", { path: <code>/v1/responses</code>, link: <a href="#preview">{t("look.pvLink")}</a> })}</p>
          </div>
        </div>
        <div className="ap-pv-foot">
          <span className="ap-pv-chip">/plan</span>
          <span className="ap-pv-dot" />
          <span className="ap-pv-send">↑</span>
        </div>
      </div>

      <div className="st-grp">
        <div className="st-row">
          <div className="st-k">
            <b>{t("look.theme")}</b>
            <span>{t("look.themeHint")}</span>
          </div>
          <div className="st-v">
            <Seg small label={t("look.theme")} value={s.ui.theme} options={opts(THEMES)} onChange={(v) => s.setTheme(v as Theme)} testId="theme-seg" />
          </div>
        </div>
        <div className="st-row">
          <div className="st-k">
            <b>{t("look.layout")}</b>
            <span>{t("look.layoutHint")}</span>
          </div>
          <div className="st-v">
            <Seg
              small
              label={t("look.layout")}
              value={look.layout}
              options={opts(LAYOUTS)}
              onChange={(v) => s.setLook({ layout: v as Layout })}
              testId="layout-seg"
            />
          </div>
        </div>
        {([
          ["missionControl", "look.missionControl"],
          ["reviewMode", "look.reviewMode"],
          ["commandPalette", "look.commandPalette"],
        ] as const).map(([key, label]) => (
          <div className="st-row" key={key}>
            <div className="st-k">
              <b>{t(label)}</b>
              <span>{key === "reviewMode" ? t("look.reviewModeHint") : tx(key === "missionControl" ? "look.missionControlHint" : "look.commandPaletteHint", { shortcut: key === "missionControl" ? (shortcut ? "⌘⇧M" : "Ctrl+Shift+M") : (shortcut ? "⌘K" : "Ctrl+K") })}</span>
            </div>
            <div className="st-v"><Toggle on={look[key]} label={t(label)} onChange={(on) => s.setLook({ [key]: on })} testId={`look-${key}`} /></div>
          </div>
        ))}
        <div className="st-row">
          <div className="st-k">
            <b>{t("look.reduceTransparency")}</b>
            <span>{t("look.reduceTransparencyHint")}</span>
          </div>
          <div className="st-v"><Toggle on={look.reduceTransparency ?? systemReduceTransparency} label={t("look.reduceTransparency")} onChange={(on) => s.setLook({ reduceTransparency: on })} testId="look-reduceTransparency" /></div>
        </div>
        <div className="st-row ap-row-col">
          <div className="st-k">
            <b>{t("look.vscodeTheme")}</b>
            <span>{t("look.vscodeThemeHint")}</span>
          </div>
          <div className="ap-theme-actions">
            <button type="button" className="st-btn" onClick={() => themeFile.current?.click()}>{t("look.vscodeImport")}</button>
            <button type="button" className="st-btn" disabled={!themeImported} onClick={() => { resetVSCodeTheme(); setThemeImported(false); setThemeImportError(""); }}>{t("look.vscodeReset")}</button>
            <input ref={themeFile} type="file" accept=".json,application/json" hidden onChange={(event) => { void onThemeImport(event.target.files?.[0]); event.target.value = ""; }} />
          </div>
          {themeImportError && <span className="ap-bg-err" role="alert">{themeImportError}</span>}
        </div>
        <div className="st-row ap-row-col">
          <div className="st-k">
            <b>{t("look.colour")}</b>
            <span>{t("look.colourHint")}</span>
          </div>
          <div className="ap-sw" role="radiogroup" aria-label={t("look.colour")} data-testid="palette">
            {PALETTES.map((p) => {
              const on = look.palette === p;
              return (
                <button
                  key={p}
                  type="button"
                  role="radio"
                  aria-checked={on}
                  className={`ap-swb${on ? " on" : ""}`}
                  onClick={() => s.setLook({ palette: p })}
                  data-testid={`palette-${p}`}
                >
                  <span className="ap-swc" data-palette={p} />
                  {paletteName(p)}
                </button>
              );
            })}
          </div>
        </div>
        <div className="st-row ap-row-col">
          <div className="st-k">
            <b>{t("look.background")}</b>
            <span>{t("look.backgroundHint")}</span>
          </div>
          <div className="ap-bg" role="radiogroup" aria-label={t("look.background")} data-testid="backgrounds">
            {tiles.map((tile) => {
              const on = look.background === tile.id;
              return (
                <button
                  key={tile.id}
                  type="button"
                  role="radio"
                  aria-checked={on}
                  className={"ap-bgb" + (on ? " on" : "")}
                  onClick={() => s.setLook({ background: tile.id })}
                  data-testid={"background-" + tile.id}
                >
                  <span className={"ap-bgi" + (tile.thumb ? "" : " tahoe")} style={tile.thumb ? { backgroundImage: 'url("' + tile.thumb + '")' } : undefined} />
                  {tile.name}
                </button>
              );
            })}
            <label className="ap-bgb ap-bg-import" data-testid="background-import">
              <input type="file" accept="image/png,image/jpeg,image/webp" onChange={(event) => { void onImport(event.target.files?.[0]); event.target.value = ""; }} />
              <span className="ap-bgi">+</span>
              {t("look.bgImport")}
            </label>
          </div>
          {importFailed && <span className="ap-bg-err" role="alert">{t("look.bgImportError")}</span>}
        </div>
        <div className="st-row">
          <div className="st-k">
            <b>{t("look.bubbles")}</b>
            <span data-testid="bubbles-hint">{t(BUBBLE_HINT[look.bubbles])}</span>
          </div>
          <div className="st-v">
            <Seg
              small
              label={t("look.bubbles")}
              value={look.bubbles}
              options={BUBBLE_STYLES.map((b) => ({ value: b, label: t(BUBBLE_NAME[b]) }))}
              onChange={(b) => s.setLook({ bubbles: b as BubbleStyle })}
              testId="bubbles-seg"
            />
          </div>
        </div>
        <div className="st-row">
          <div className="st-k">
            <b>{t("look.size")}</b>
            <span>{t("look.sizeHint")}</span>
          </div>
          <div className="st-v">
            <Seg
              small
              label={t("look.size")}
              value={look.text}
              options={opts(SIZES)}
              onChange={(v) => s.setLook({ text: v as TextSize })}
              testId="text-seg"
            />
          </div>
        </div>
      </div>
    </div>
  );
}
