import { useRef, useState } from "react";
import { t } from "../../i18n";
import { useStore } from "../../state/store";

export function ThreadAccess({ bot, thread }: { bot: string; thread: string }) {
  const s = useStore();
  const row = s.threads[bot]?.find((item) => item.thread === thread);
  const mainChat = s.chats[bot]?.sessionId === thread ? s.chats[bot] : undefined;
  const autoApprove = row?.auto_approve ?? mainChat?.auto_approve ?? false;
  const exists = !!row || !!mainChat;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const confirmed = useRef(false);
  const change = async (enabled: boolean) => {
    if (busy || !exists || autoApprove === enabled) return;
    if (enabled && !confirmed.current) {
      if (typeof window === "undefined" || !window.confirm(t("codex.fullAccessConfirm"))) return;
      confirmed.current = true;
    }
    setBusy(true);
    setError("");
    try {
      await s.setThreadAutoApprove(bot, thread, enabled);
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
        <button type="button" aria-pressed={!autoApprove} disabled={busy || !exists} onClick={() => void change(false)}>
          {t("codex.askFirst")}
        </button>
        <button type="button" aria-pressed={autoApprove} disabled={busy || !exists} onClick={() => void change(true)}>
          {t("codex.fullAccess")}
        </button>
      </div>
      {error && <span className="codex-access-error" role="alert">{error}</span>}
    </div>
  );
}
