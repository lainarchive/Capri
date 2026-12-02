import type { Bot } from "../../lib/protocol";
import type { Chat } from "../../state/store";
import { useStore } from "../../state/store";
import { slots } from "../../features";
import { Avatar, Pill } from "../../ui";
import { isMac } from "../../app/shortcuts";
import { reasoningLabel, reasoningPill } from "../model/levels";
import { t } from "../../i18n";
import { PanelButton, tabPicked } from "./PanelButton";
import { ContextMeter } from "../ContextMeter";
import { TerminalToggle } from "./TerminalToggle";

export { reasoningLabel };

/** Header: avatar + name (toggles Details), the places chip slot, and on the right the model control plus the
 *  right panel's button. */
export function Header({ bot, chat }: { bot: Bot; chat: Chat | undefined }) {
  const s = useStore();
  const Picker = slots.modelPicker;
  const model = chat?.model || bot.model;
  const reasoning = reasoningPill(chat?.reasoning ?? "", chat?.reasoningWire);
  return (
    <header className="head" data-testid="header">
      <button
        type="button"
        className="who-btn"
        onClick={() => {
          if (!s.ui.panelOpen && s.ui.look.layout === "codex" && !tabPicked("codex")) s.setPanelTab("diff");
          else s.togglePanel();
        }}
        aria-expanded={s.ui.panelOpen}
        title={t("head.details", { key: isMac() ? "⌘." : "Ctrl+." })}
        data-testid="who"
      >
        <Avatar bot={bot.name} size={26} />
        <span className="head-title">{bot.display_name}</span>
      </button>
      <div className="head-right" data-testid="head-right">
        <ContextMeter bot={bot} compact />
        {s.ui.look.layout === "codex" ? null : Picker ? (
          <Picker bot={bot} chat={chat} />
        ) : (
          <Pill as="span" className="model-pill">
            <span data-testid="model-label" title={model}>
              {model}
            </span>
            {reasoning && (
              <>
                <span className="sep" />
                <span className="eff">{reasoning}</span>
              </>
            )}
          </Pill>
        )}
        {s.ui.look.layout === "codex" && <TerminalToggle />}
        <PanelButton bot={bot} />
      </div>
    </header>
  );
}
