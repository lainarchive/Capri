import { TerminalIcon } from "../../ui";
import { t } from "../../i18n";
import { toggleTerminal, useTermPanel } from "../../terminal/state";

export function TerminalToggle() {
  const panel = useTermPanel();
  return (
    <button
      type="button"
      className="codex-terminal-toggle"
      aria-label={t("codex.terminal")}
      title={t("codex.terminal")}
      aria-pressed={panel.open}
      onClick={toggleTerminal}
      data-testid="codex-terminal-toggle"
    >
      <TerminalIcon />
    </button>
  );
}
