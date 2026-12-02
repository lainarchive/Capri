import { useEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import { capriApi } from "../../lib/capriApi";
import { useStore } from "../../state/store";

type Autonomy = "off" | "low" | "medium" | "high";
const LEVELS: Autonomy[] = ["off", "low", "medium", "high"];

export function ThreadAccess({ bot, thread }: { bot: string; thread: string }) {
  const s = useStore();
  const row = s.threads[bot]?.find((item) => item.thread === thread);
  const mainChat = s.chats[bot]?.sessionId === thread ? s.chats[bot] : undefined;
  const autonomy = row?.autonomy ?? mainChat?.autonomy ?? ((row?.auto_approve ?? mainChat?.auto_approve) ? "high" : "low");
  const checkLoop = row?.check_loop ?? mainChat?.checkLoop ?? true;
  const exists = !!row || !!mainChat;
  const [sandboxEnabled, setSandboxEnabled] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const confirmed = useRef(false);
  useEffect(() => {
    let active = true;
    void capriApi<{ enabled: boolean }>("GET", "/api/sandbox")
      .then((settings) => {
        if (active) setSandboxEnabled(settings.enabled);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);
  const change = async (next: Autonomy) => {
    if (busy || !exists || autonomy === next) return;
    if (next === "high" && !confirmed.current) {
      if (typeof window === "undefined" || !window.confirm(t("codex.fullAccessConfirm"))) return;
      confirmed.current = true;
    }
    setBusy(true);
    setError("");
    try {
      await s.setThreadAutonomy(bot, thread, next);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="codex-access-wrap">
      <div className="codex-access" role="group" aria-label={t("codex.access")}>
        <span>{t("codex.access")}</span>
        {LEVELS.map((level) => (
          <button
            key={level}
            type="button"
            title={t(`codex.autonomy.${level}.hint`)}
            aria-pressed={autonomy === level}
            disabled={busy || !exists}
            onClick={() => void change(level)}
          >
            {t(`codex.autonomy.${level}`)}
          </button>
        ))}
        {autonomy === "high" && sandboxEnabled && <small className="codex-sandboxed">{t("codex.sandboxed")}</small>}
      </div>
      <label className="codex-check-loop" title="Run the project's check after edited files change">
        <input
          type="checkbox"
          checked={checkLoop}
          disabled={busy || !exists}
          onChange={(event) => void s.setThreadCheckLoop(bot, thread, event.target.checked).catch((reason) => setError(String(reason)))}
        />
        Check after edits
      </label>
      <small className="codex-cli-disclaimer">{t("codex.cliDisclaimer")}</small>
      {error && <span className="codex-access-error" role="alert">{error}</span>}
    </div>
  );
}
