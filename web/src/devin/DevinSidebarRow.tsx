import { useEffect, useState } from "react";
import capriMark from "../assets/capri-mark.png";
import { capriApi } from "../lib/capriApi";
import { useStore } from "../state/store";
import { t } from "../i18n";
import { DEVIN_SETTINGS_EVENT, isDevinConfigured, type DevinSettingsView } from "./types";
import "./devin.css";

export function DevinSidebarRow() {
  const s = useStore();
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    let live = true;
    const refresh = () => {
      void capriApi<DevinSettingsView>("GET", "/api/settings/devin").then(
        (settings) => live && setVisible(isDevinConfigured(settings)),
        () => live && setVisible(false),
      );
    };
    refresh();
    window.addEventListener(DEVIN_SETTINGS_EVENT, refresh);
    return () => {
      live = false;
      window.removeEventListener(DEVIN_SETTINGS_EVENT, refresh);
    };
  }, []);

  if (!visible) return null;
  return (
    <button
      className={`devin-sidebar-row${s.ui.view === "devin" ? " on" : ""}`}
      type="button"
      aria-current={s.ui.view === "devin" ? "page" : undefined}
      data-testid="devin-sidebar-row"
      onClick={() => s.openDevinChat()}
    >
      <img src={capriMark} alt="" />
      <span><b>Capri</b><small>{t("devin.bot")}</small></span>
    </button>
  );
}
