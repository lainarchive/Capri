// Settings > General > Appearance: theme, colour set, bubble style and text size, with a live preview.
// The choices only change how Capri looks on this computer (saved in localStorage).
import { useStore, PALETTES, BUBBLE_STYLES, type BubbleStyle, type Layout, type Palette, type TextSize, type Theme } from "../state/store";
import { Seg } from "../chat/model/Seg";
import { t, tx, type Key } from "../i18n";
import { Toggle } from "../pages/kit";
import { isMacPlatform } from "../lib/power";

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
